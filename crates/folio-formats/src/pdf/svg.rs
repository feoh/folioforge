//! Write an SVG image anew for the programs that draw it. An SVG image is
//! untrusted input to them: it can include files, load images and stylesheets,
//! run scripts and repeat its parts without end. What they get is composed of
//! the elements listed below. Its references name parts of the image itself or
//! hold a PNG or JPEG image, and its stylesheets have only plain rules. No
//! part of the source is copied without a check, and it has no document type.

use super::images::{MAX_PIXELS, declared_pixels, raster_extension};
use crate::xml_tree::{self, Content, Element};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::bufread::GzDecoder;
use folio_core::model::ValidationLimits;
use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::rc::Rc;

const NAMESPACE: &str = "http://www.w3.org/2000/svg";
/// The space between elements counts among the nodes, too.
const LIMITS: ValidationLimits = ValidationLimits {
    max_depth: 128,
    max_nodes: 600_000,
};
/// Most elements to draw, with those that `use` and others repeat.
const MAX_DRAWN: u64 = 400_000;
/// Most references to follow for that count.
const MAX_REFERENCES: usize = 4_000_000;
/// Most references from one part to the next, such as `use` of a `use`.
const MAX_REFERENCE_DEPTH: usize = 12;
/// Most pixels of the canvas, 8,192 by 8,192 for example. A filter needs about
/// 13 bytes for each.
const MAX_CANVAS: f64 = (1u32 << 26) as f64;

/// Elements that only draw, or hold what others draw.
const ELEMENTS: &[&str] = &[
    "a",
    "circle",
    "clipPath",
    "defs",
    "ellipse",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "filter",
    "g",
    "image",
    "line",
    "linearGradient",
    "marker",
    "mask",
    "path",
    "pattern",
    "polygon",
    "polyline",
    "radialGradient",
    "rect",
    "stop",
    "style",
    "svg",
    "switch",
    "symbol",
    "text",
    "textPath",
    "tspan",
    "use",
];
/// Elements that can hold something to see and are left out.
const LEFT_OUT: &[&str] = &["foreignObject", "feImage", "tref"];
/// Functions of CSS that take only numbers, colors and names. `url` is judged
/// by its address.
const FUNCTIONS: &[&str] = &[
    "blur",
    "brightness",
    "calc",
    "circle",
    "clamp",
    "contrast",
    "drop-shadow",
    "ellipse",
    "grayscale",
    "hsl",
    "hsla",
    "hue-rotate",
    "hwb",
    "inset",
    "invert",
    "lab",
    "lch",
    "matrix",
    "matrix3d",
    "max",
    "min",
    "oklab",
    "oklch",
    "opacity",
    "polygon",
    "rgb",
    "rgba",
    "rotate",
    "saturate",
    "scale",
    "scalex",
    "scaley",
    "sepia",
    "skewx",
    "skewy",
    "translate",
    "translatex",
    "translatey",
    "var",
];

/// Most gzip members of one file. Each needs a new decoder, however short it is.
const MAX_GZIP_MEMBERS: usize = 1_000;

/// Most attributes of one element that are written. None needs this many.
const MAX_ATTRIBUTES: usize = 128;
/// Most attributes of one element that are read. An image with more is refused.
const MAX_READ_ATTRIBUTES: usize = 1_000;

/// An SVG image that is safe to draw.
#[derive(Debug)]
pub(super) struct Drawing {
    pub(super) markup: String,
    /// How many references and other parts it lost that could be visible.
    pub(super) left_out: usize,
    /// How many fonts it lost, which only programs that show HTML would use.
    pub(super) left_out_fonts: usize,
}

pub(super) fn is_compressed(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x1f\x8b")
}

/// Unpack a compressed image to at most `limit` bytes. Several gzip members
/// are one text, as gzip has it, and every byte of the file belongs to one of
/// them. `rewritten` refuses what is compressed again.
pub(super) fn unpacked(mut bytes: &[u8], limit: u64) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    let mut members = 0;
    while !bytes.is_empty() {
        if !is_compressed(bytes) {
            return Err("other data follows its compressed data".to_owned());
        }
        members += 1;
        if members > MAX_GZIP_MEMBERS {
            return Err(format!(
                "it has more than {MAX_GZIP_MEMBERS} compressed parts"
            ));
        }
        let mut decoder = GzDecoder::new(bytes);
        // One byte more than allowed shows that there is too much.
        let rest = limit.saturating_sub(output.len() as u64).saturating_add(1);
        decoder
            .by_ref()
            .take(rest)
            .read_to_end(&mut output)
            .map_err(|error| format!("its compressed data is damaged: {error}"))?;
        if output.len() as u64 > limit {
            return Err(format!(
                "it unpacks to more than the {limit} bytes left for it"
            ));
        }
        bytes = decoder.into_inner();
    }
    Ok(output)
}

/// Write the image anew, or say what in it is not supported.
pub(super) fn rewritten(bytes: &[u8]) -> Result<Drawing, String> {
    counted(bytes).map(|(drawing, _)| drawing)
}

/// Write the image anew. Says also how many elements it draws at most.
fn counted(bytes: &[u8]) -> Result<(Drawing, u64), String> {
    if is_compressed(bytes) {
        return Err("it is compressed more than once".to_owned());
    }
    let source = std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_owned())?;
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let content = xml_tree::parse_with_attribute_limit(source, LIMITS, MAX_READ_ATTRIBUTES)?;
    let mut elements = content.iter().filter_map(|part| match part {
        Content::Element(element) => Some(element),
        Content::Text(_) => None,
    });
    let (Some(root), None) = (elements.next(), elements.next()) else {
        return Err("it is not one element".to_owned());
    };
    // Like librsvg, accept a drawing without a namespace.
    if root.name != "svg" || !matches!(&*root.namespace, NAMESPACE | "") {
        return Err("its first element is not svg".to_owned());
    }
    let has_font_units = check_canvas(root)?;
    let mut writer = Writer {
        namespace: &root.namespace,
        output: String::with_capacity(source.len()),
        left_out: 0,
        left_out_fonts: 0,
        pixels: 0,
        parts: HashMap::new(),
        rules: HashMap::new(),
        any_element: Uses::new(),
        styled: HashSet::new(),
        has_pattern: has_element(root, "pattern"),
        has_rules_for_identifiers: false,
        left_out_identifiers: 0,
        has_font_units,
        nodes: Vec::new(),
        followed: 0,
    };
    writer.element(root, true, 0)?;
    let drawn = writer.check_repetition()?;
    if writer.has_rules_for_identifiers {
        writer.left_out += writer.left_out_identifiers;
    }
    let drawing = Drawing {
        markup: writer.output,
        left_out: writer.left_out,
        left_out_fonts: writer.left_out_fonts,
    };
    Ok((drawing, drawn))
}

/// Whether an element of this name is somewhere in the image.
fn has_element(element: &Element, name: &str) -> bool {
    element.name == name || element.elements().any(|child| has_element(child, name))
}

/// Whether this is written as a space, or could be read as one.
fn is_space(ch: char) -> bool {
    ch.is_whitespace() || ch.is_control() || matches!(ch, '\u{fffe}' | '\u{ffff}')
}

/// Refuse a canvas that takes much memory, however small the image is. Says
/// whether its size depends on that of a letter, which is taken for the usual.
fn check_canvas(root: &Element) -> Result<bool, String> {
    let attribute = |name: &str| {
        let value = root.attributes.iter().find(|(key, _)| key == name)?;
        Some(value.1.trim_matches([' ', '\t', '\n']))
    };
    let view_box: Vec<f64> = attribute("viewBox")
        .unwrap_or_default()
        .split(|ch: char| ch == ',' || is_space(ch))
        .filter(|number| !number.is_empty())
        .map(|number| number.parse().map_or(f64::NAN, f64::abs))
        .collect();
    let (box_width, box_height) = match view_box[..] {
        [_, _, width, height] if width != 0.0 && height != 0.0 => (width, height),
        [] | [_, _, _, _] => (1024.0, 1024.0),
        // A program may read other numbers than these.
        _ => (f64::NAN, f64::NAN),
    };
    let mut has_font_units = false;
    // The size, and the share of what it would be if it were not given.
    // Something that is no plain size counts as endless.
    let mut plain = |name: &str| {
        let value = attribute(name).filter(|value| !matches!(*value, "" | "auto"));
        let Some(value) = value else {
            return (None, 1.0);
        };
        let digits = value.trim_end_matches(|ch: char| ch.is_ascii_alphabetic() || ch == '%');
        let unit = value[digits.len()..].to_ascii_lowercase();
        has_font_units |= matches!(unit.as_str(), "em" | "rem" | "ex" | "ch");
        let pixels = match unit.as_str() {
            "" | "px" => 1.0,
            "%" => 0.01,
            "in" => 96.0,
            "cm" => 96.0 / 2.54,
            "mm" => 96.0 / 25.4,
            "q" => 96.0 / 101.6,
            "pt" => 96.0 / 72.0,
            "pc" | "em" | "rem" => 16.0,
            "ex" | "ch" => 8.0,
            _ => f64::INFINITY,
        };
        let number = digits
            .trim_matches([' ', '\t', '\n'])
            .parse()
            .map_or(f64::INFINITY, f64::abs)
            * pixels;
        if unit == "%" {
            (None, number)
        } else {
            (Some(number), 1.0)
        }
    };
    let ((width, wide), (height, high)) = (plain("width"), plain("height"));
    // A side that is not given can follow from the other one.
    let side = |given: Option<f64>, other: Option<f64>, own: f64, others: f64| {
        given.unwrap_or_else(|| match other {
            Some(other) if other * own / others > own => other * own / others,
            _ => own,
        })
    };
    let area = side(width, height, box_width, box_height)
        * side(height, width, box_height, box_width)
        * wide
        * high;
    // This is false also for something that is no number.
    if area <= MAX_CANVAS {
        Ok(has_font_units)
    } else {
        Err(format!(
            "its canvas has more than {MAX_CANVAS} pixels, or no size"
        ))
    }
}

/// An element that was written, for `Writer::check_repetition`.
#[derive(Default)]
struct Node {
    parent: usize,
    kind: Kind,
    children: Vec<usize>,
    uses: Uses,
    /// Properties that its attributes set to a color or nothing. It does not
    /// inherit them unless a style of the image sets them, too.
    set: Vec<Use>,
    /// Its name, identifier and classes, as selectors write them, but all in
    /// small letters.
    names: Vec<String>,
    /// Letters that it holds itself. Each can be painted alone.
    letters: u64,
    /// Most points of the line that it draws.
    points: u64,
    /// What it draws, once that is known.
    drawn: Option<Drawn>,
    is_being_counted: bool,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Kind {
    /// Holds others and paints nothing itself.
    #[default]
    Group,
    /// Is painted with what it inherits.
    Shape,
    /// Hands on what it inherits to what it repeats.
    Repeat,
    Pattern,
    Marker,
    /// Holds colors or steps of a filter, and is never painted.
    Colors,
}

/// What a reference to an element can be for. Some drawings give a path and
/// its gradient the same identifier.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Role {
    Paint,
    Marker,
    Other,
}

impl Kind {
    fn role(self) -> Role {
        match self {
            Self::Colors | Self::Pattern => Role::Paint,
            Self::Marker => Role::Marker,
            Self::Group | Self::Shape | Self::Repeat => Role::Other,
        }
    }

    fn of(name: &str) -> Self {
        match name {
            // A link in a text holds letters.
            "a" | "circle" | "ellipse" | "line" | "path" | "polygon" | "polyline" | "rect"
            | "text" | "textPath" | "tspan" => Self::Shape,
            "use" => Self::Repeat,
            "pattern" => Self::Pattern,
            "marker" => Self::Marker,
            "linearGradient" | "radialGradient" | "stop" | "filter" => Self::Colors,
            _ if name.starts_with("fe") => Self::Colors,
            _ => Self::Group,
        }
    }
}

#[derive(Clone, Copy)]
struct Drawn {
    elements: u64,
    points: u64,
}

/// What a reference to a part is for.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Use {
    Link,
    /// Drawn once for the element, whatever that holds.
    Once,
    // These are inherited.
    Fill,
    Stroke,
    MarkerStart,
    MarkerEnd,
    // Drawn at every point of a line.
    Marker,
    MarkerMid,
}

impl Use {
    /// What a property that can refer to a part does with it. No other property
    /// may have a reference.
    fn of(property: &str) -> Option<Self> {
        Some(match property {
            "fill" => Self::Fill,
            "stroke" => Self::Stroke,
            "marker-start" => Self::MarkerStart,
            "marker-end" => Self::MarkerEnd,
            "marker" => Self::Marker,
            "marker-mid" => Self::MarkerMid,
            "mask" | "clip-path" | "filter" => Self::Once,
            _ => return None,
        })
    }

    /// Whether an element can draw such a part for this.
    fn draws(self, element: Kind, part: Kind) -> bool {
        match self {
            // Gradients and patterns take what they lack from others.
            Self::Link if element.role() == Role::Paint => part.role() == Role::Paint,
            Self::Link => part.role() != Role::Paint,
            Self::Once => part != Kind::Shape,
            Self::Fill | Self::Stroke => part.role() == Role::Paint,
            _ => part.role() == Role::Marker,
        }
    }

    /// Whether an attribute with this value ends the inheritance. To be a color
    /// is no use for a marker, and `marker` is not an attribute.
    fn is_ended_by(self, value: &str) -> bool {
        match self {
            Self::Fill | Self::Stroke => is_color_or_none(value),
            Self::MarkerStart | Self::MarkerMid | Self::MarkerEnd => value == "none",
            Self::Marker | Self::Link | Self::Once => false,
        }
    }

    fn is_inherited(self) -> bool {
        !matches!(self, Self::Link | Self::Once)
    }

    fn is_on_every_point(self) -> bool {
        matches!(self, Self::Marker | Self::MarkerMid)
    }
}

/// References to parts of the image.
type Uses = HashSet<(Use, Rc<str>)>;

struct Writer<'a> {
    /// The namespace of the elements to write.
    namespace: &'a str,
    output: String,
    left_out: usize,
    left_out_fonts: usize,
    /// Pixels of all images inside.
    pixels: u64,
    /// The elements with an identifier, at most one of each `Role`.
    parts: HashMap<Rc<str>, Vec<usize>>,
    /// What the rules of stylesheets refer to, by the elements they are for.
    rules: HashMap<String, Uses>,
    any_element: Uses,
    /// What styles and rules set anywhere, with any value.
    styled: HashSet<Use>,
    has_pattern: bool,
    has_rules_for_identifiers: bool,
    left_out_identifiers: usize,
    /// Whether the size of the canvas depends on that of a letter.
    has_font_units: bool,
    nodes: Vec<Node>,
    /// References followed so far to count what is drawn.
    followed: usize,
}

impl Writer<'_> {
    fn push_escaped(&mut self, text: &str) {
        for ch in text.chars() {
            match ch {
                '&' => self.output.push_str("&amp;"),
                '<' => self.output.push_str("&lt;"),
                '>' => self.output.push_str("&gt;"),
                '"' => self.output.push_str("&quot;"),
                '\t' | '\n' => self.output.push(ch),
                // XML has no other control characters.
                _ if ch.is_control() || matches!(ch, '\u{fffe}' | '\u{ffff}') => {
                    self.output.push(' ');
                }
                _ => self.output.push(ch),
            }
        }
    }

    fn push_attribute(&mut self, name: &str, value: &str) {
        self.output.push(' ');
        self.output.push_str(name);
        self.output.push_str("=\"");
        self.push_escaped(value);
        self.output.push('"');
    }

    /// Write an element with its content. Returns its place in `nodes`, or
    /// nothing if it was left out.
    fn element(
        &mut self,
        element: &Element,
        is_root: bool,
        parent: usize,
    ) -> Result<Option<usize>, String> {
        // A drawing without a namespace may still name it for some elements.
        let is_svg = *element.namespace == *self.namespace
            || self.namespace.is_empty() && *element.namespace == *NAMESPACE;
        if !is_svg {
            return Ok(None);
        }
        let name = element.name.as_str();
        if !ELEMENTS.contains(&name) {
            self.left_out += usize::from(LEFT_OUT.contains(&name));
            return Ok(None);
        }
        let link = match self.link(element)? {
            Link::Missing => {
                self.left_out += 1;
                // Without its image, this has nothing to draw.
                if name == "image" {
                    return Ok(None);
                }
                None
            }
            Link::None => None,
            Link::To(address) => Some(address),
        };
        let index = self.nodes.len();
        self.nodes.push(Node {
            parent,
            kind: Kind::of(name),
            ..Node::default()
        });
        let mut uses = Uses::new();
        self.output.push('<');
        self.output.push_str(name);
        if is_root {
            self.push_attribute("xmlns", NAMESPACE);
            self.push_attribute("xmlns:xlink", xml_tree::XLINK);
        }
        if let Some(address) = link {
            if let Some(id) = address.strip_prefix('#') {
                uses.insert((Use::Link, id.into()));
            }
            self.push_attribute("xlink:href", &address);
        }
        self.attributes(element, index, &mut uses, is_root);
        if name == "style" {
            self.output.push('>');
            let source = element.text();
            let sheet = self.stylesheet(&source)?;
            self.push_escaped(&sheet);
        } else {
            self.output.push('>');
            for child in &element.children {
                match child {
                    Content::Text(text) => {
                        // Text between other elements is not drawn.
                        if self.nodes[index].kind == Kind::Shape {
                            let letters = text.chars().filter(|ch| !ch.is_whitespace());
                            self.nodes[index].letters += letters.count() as u64;
                        }
                        self.push_escaped(text);
                    }
                    Content::Element(child) => {
                        if let Some(child) = self.element(child, false, index)? {
                            self.nodes[index].children.push(child);
                        }
                    }
                }
            }
        }
        self.output.push_str("</");
        self.output.push_str(name);
        self.output.push('>');
        self.nodes[index].uses = uses;
        Ok(Some(index))
    }

    fn attributes(&mut self, element: &Element, index: usize, uses: &mut Uses, is_root: bool) {
        let mut written: Vec<&str> = Vec::new();
        for (name, value) in &element.attributes {
            let name = name.as_str();
            if name == "xml:space" && matches!(value.as_str(), "preserve" | "default") {
                if !written.contains(&name) {
                    written.push(name);
                    self.push_attribute(name, value);
                }
                continue;
            }
            // This leaves out every other attribute with a prefix. Scripts and
            // addresses have names of their own.
            let is_plain = name.starts_with(|ch: char| ch.is_ascii_alphabetic())
                && name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-');
            let lower = name.to_ascii_lowercase();
            if !is_plain
                || lower.starts_with("on")
                || lower.starts_with("data-")
                || lower.starts_with("aria-")
                || matches!(
                    lower.as_str(),
                    "href" | "src" | "role" | "xmlns" | "base" | "target" | "ping"
                )
                || written.contains(&name)
            {
                continue;
            }
            if written.len() >= MAX_ATTRIBUTES {
                self.left_out += 1;
                continue;
            }
            if is_root && self.has_font_units && name == "font-size" {
                self.left_out += 1;
                continue;
            }
            written.push(name);
            match name {
                "id" => {
                    let role = self.nodes[index].kind.role();
                    let parts = self.parts.entry(value.as_str().into()).or_default();
                    // The first element with an identifier has it. Another one
                    // would leave open which part is meant.
                    if parts
                        .iter()
                        .any(|part| self.nodes[*part].kind.role() == role)
                    {
                        self.left_out_identifiers += 1;
                    } else {
                        parts.push(index);
                        self.push_attribute(name, value);
                    }
                }
                "class" => {
                    self.push_attribute(name, value);
                }
                "style" => {
                    let declarations = self.declarations(value, uses, is_root);
                    self.push_attribute(name, &declarations);
                }
                _ => match self.checked_references(name, value) {
                    Some(ids) => {
                        if let Some(purpose) = Use::of(name) {
                            if ids.is_empty() && purpose.is_ended_by(value) {
                                self.nodes[index].set.push(purpose);
                            }
                            uses.extend(ids.into_iter().map(|id| (purpose, id.into())));
                        }
                        if matches!(name, "d" | "points") {
                            // A point takes at least two characters.
                            self.nodes[index].points = value.len() as u64 / 2 + 1;
                        }
                        self.push_attribute(name, value);
                    }
                    None => self.left_out += 1,
                },
            }
        }
        // Rules may come after what they are for, so only note who it is.
        let attribute = |name: &str| {
            let attribute = element.attributes.iter().find(|(key, _)| key == name);
            attribute.map_or("", |(_, value)| value)
        };
        let mut names = vec![
            element.name.to_lowercase(),
            format!("#{}", attribute("id").to_lowercase()),
        ];
        // Programs differ in where they split these.
        let classes = attribute("class").to_lowercase();
        let apart = classes
            .split(is_space)
            .chain(classes.split_ascii_whitespace())
            .filter(|class| !class.is_empty());
        names.extend(apart.map(|class| format!(".{class}")));
        self.nodes[index].names = names;
    }

    /// Where a `href` leads.
    fn link(&mut self, element: &Element) -> Result<Link, String> {
        let address = element
            .attributes
            .iter()
            .find(|(name, _)| name == "href")
            .map(|(_, value)| value.as_str())
            .or_else(|| element.attribute_in(xml_tree::XLINK, "href"));
        let Some(address) = address.map(str::trim).filter(|address| !address.is_empty()) else {
            return Ok(Link::None);
        };
        Ok(match element.name.as_str() {
            "a" => {
                let is_web = ["https://", "http://", "mailto:"]
                    .iter()
                    .any(|scheme| address.starts_with(scheme));
                let is_plain = address
                    .bytes()
                    .all(|byte| byte.is_ascii_graphic() && !b"'\"\\<>{}|^`".contains(&byte));
                if is_web && is_plain {
                    Link::To(address.to_owned())
                } else {
                    Link::None
                }
            }
            "image" => match self.embedded_image(address)? {
                Some(address) => Link::To(address),
                None => Link::Missing,
            },
            "style" => Link::Missing,
            _ => match address.strip_prefix('#') {
                Some(id) if is_reference(id) => Link::To(address.to_owned()),
                _ => Link::Missing,
            },
        })
    }

    /// The address of a PNG or JPEG image that is inside the drawing, or
    /// nothing if it is any other image.
    fn embedded_image(&mut self, address: &str) -> Result<Option<String>, String> {
        let Some((kind, data)) = address
            .strip_prefix("data:")
            .and_then(|rest| rest.split_once(','))
        else {
            return Ok(None);
        };
        let kind = kind.to_ascii_lowercase();
        if !kind.starts_with("image/") || !kind.ends_with(";base64") {
            return Ok(None);
        }
        let data: String = data.chars().filter(|ch| !ch.is_whitespace()).collect();
        let Ok(bytes) = STANDARD.decode(data) else {
            return Ok(None);
        };
        // The data decide what it is, not what the address says.
        let Some(extension) = raster_extension(&bytes) else {
            return Ok(None);
        };
        let Some(pixels) = declared_pixels(&bytes, extension) else {
            return Ok(None);
        };
        self.pixels = self.pixels.saturating_add(pixels);
        if self.pixels > MAX_PIXELS {
            return Err(format!(
                "the images in it have more than {MAX_PIXELS} pixels"
            ));
        }
        let kind = if extension == "png" { "png" } else { "jpeg" };
        Ok(Some(format!(
            "data:image/{kind};base64,{}",
            STANDARD.encode(bytes)
        )))
    }

    /// The parts of the image that a property refers to, or nothing if it must
    /// not be passed on: because it could refer to anything else, or because it
    /// could draw a part more often than `check_repetition` counts.
    fn checked_references<'v>(&self, property: &str, value: &'v str) -> Option<Vec<&'v str>> {
        let (ids, words) = references(value)?;
        let purpose = Use::of(property);
        // Text can keep to the inside of a shape, which is not drawn for that.
        let is_drawn = !matches!(property, "shape-inside" | "shape-subtract");
        if purpose.is_none() && !ids.is_empty() && is_drawn {
            return None;
        }
        // An element takes a mask from the one around it only if it says so.
        let inherits_a_part = words.contains("inherit")
            && ["mask", "clip", "filter"]
                .iter()
                .any(|name| property.contains(name))
            && !matches!(property, "clip-rule" | "color-interpolation-filters");
        // The parts of a marker can be painted with the pattern of its line.
        let is_from_line = self.has_pattern && words.contains("context-");
        (!inherits_a_part && !is_from_line).then_some(ids)
    }

    /// The declarations of a style that name nothing outside.
    /// Those of the first element may not change the size of the canvas.
    fn declarations(&mut self, source: &str, uses: &mut Uses, is_root: bool) -> String {
        let mut output = String::new();
        for declaration in split_outside(&without_comments(source), ';') {
            let Some((property, value)) = declaration.split_once(':') else {
                self.left_out += usize::from(declaration.contains('('));
                continue;
            };
            let (property, value) = (property.trim(), value.trim());
            let is_name = !property.is_empty()
                && property
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
            let lower = property.to_ascii_lowercase();
            let is_font = self.has_font_units && matches!(lower.as_str(), "font" | "font-size");
            if is_root && (is_size(property) || is_font) || !is_name || lower == "all" {
                self.left_out += 1;
                continue;
            }
            let purpose = Use::of(&lower);
            match self.checked_references(&lower, value) {
                Some(ids) => {
                    if let Some(purpose) = purpose {
                        self.styled.insert(purpose);
                        // The short property sets the three others.
                        if purpose == Use::Marker {
                            self.styled
                                .extend([Use::MarkerStart, Use::MarkerMid, Use::MarkerEnd]);
                        }
                        uses.extend(ids.into_iter().map(|id| (purpose, id.into())));
                    }
                    output.push_str(property);
                    output.push(':');
                    output.push_str(value);
                    output.push(';');
                }
                None => self.left_out += 1,
            }
        }
        output
    }

    /// The plain rules of a stylesheet. Rules that start with `@` are left
    /// out; librsvg does not follow them either, other than `@import`.
    fn stylesheet(&mut self, source: &str) -> Result<String, String> {
        let source = without_comments(source);
        let mut output = String::new();
        let mut rest = source.trim_start();
        while !rest.is_empty() {
            let (prelude, body, after) = next_rule(rest);
            rest = after.trim_start();
            let prelude = prelude.trim();
            if prelude.starts_with('@') {
                let is_harmless = ["@charset", "@font-face", "@keyframes"]
                    .iter()
                    .any(|name| prelude.starts_with(name));
                self.left_out += usize::from(!is_harmless);
                self.left_out_fonts += usize::from(prelude.starts_with("@font-face"));
                continue;
            }
            let Some(body) = body else {
                self.left_out += usize::from(!prelude.is_empty());
                continue;
            };
            let is_selector = !prelude.is_empty()
                && is_closed(prelude)
                && !prelude.to_ascii_lowercase().contains("url(")
                && prelude.chars().all(|ch| {
                    ch.is_alphanumeric()
                        || ch.is_ascii_whitespace()
                        || "-_.#*,>+~:=[]\"'()^$|".contains(ch)
                });
            if !is_selector || body.contains(['{', '}']) {
                self.left_out += 1;
                continue;
            }
            let mut uses = Uses::new();
            self.has_rules_for_identifiers |= prelude.contains(['#', '[']);
            let is_for_root = may_select_root(prelude);
            let declarations = self.declarations(body, &mut uses, is_for_root);
            if !uses.is_empty() {
                self.note_rule(prelude, &uses)?;
            }
            output.push_str(prelude);
            output.push('{');
            output.push_str(&declarations);
            output.push_str("}\n");
        }
        Ok(output)
    }

    /// Count work that can grow faster than the image.
    fn follow(&mut self, references: usize) -> Result<(), String> {
        self.followed = self.followed.saturating_add(references);
        if self.followed > MAX_REFERENCES {
            return Err("it repeats its parts too often".to_owned());
        }
        Ok(())
    }

    /// Remember which elements a rule with references is for.
    fn note_rule(&mut self, selector: &str, uses: &Uses) -> Result<(), String> {
        for part in selector.split(',') {
            self.follow(uses.len() + 1)?;
            let noted = match subject(part) {
                Some(subject) => self.rules.entry(subject).or_default(),
                None => &mut self.any_element,
            };
            noted.extend(uses.iter().cloned());
        }
        Ok(())
    }

    /// Refuse an image whose parts repeat each other so often that drawing it
    /// takes very long or much memory.
    ///
    /// This counts more than is drawn, but never less, whatever a program makes
    /// of the styles: an element is taken to be painted with every reference
    /// that it or anything around it has, or that a rule could give it, all at
    /// once. Returns that count.
    fn check_repetition(&mut self) -> Result<u64, String> {
        let mut painted: Vec<Rc<Uses>> = Vec::with_capacity(self.nodes.len());
        // Every element comes after the one that holds it.
        for index in 0..self.nodes.len() {
            self.follow(self.any_element.len())?;
            let mut uses = std::mem::take(&mut self.nodes[index].uses);
            uses.extend(self.any_element.iter().cloned());
            for name in std::mem::take(&mut self.nodes[index].names) {
                self.follow(1 + self.rules.get(&name).map_or(0, HashSet::len))?;
                uses.extend(self.rules.get(&name).into_iter().flatten().cloned());
            }
            let node = &mut self.nodes[index];
            let mut own: Uses = uses
                .iter()
                .filter(|(purpose, _)| purpose.is_inherited())
                .cloned()
                .collect();
            uses.retain(|(purpose, _)| !purpose.is_inherited());
            node.uses = uses;
            let outer = painted.get(node.parent).filter(|_| index > 0).cloned();
            let outer = outer.unwrap_or_default();
            // Most elements only inherit, and share what they do.
            if own.is_empty() && node.set.is_empty() {
                painted.push(outer);
                continue;
            }
            let mut set = std::mem::take(&mut node.set);
            set.retain(|purpose| !self.styled.contains(purpose));
            self.follow(outer.len() + own.len())?;
            let is_inherited = |(purpose, _): &&(Use, Rc<str>)| !set.contains(purpose);
            own.extend(outer.iter().filter(is_inherited).cloned());
            painted.push(Rc::new(own));
        }
        self.count_drawn(0, 0, &painted).map(|drawn| drawn.elements)
    }

    /// The parts that a reference can mean.
    fn drawn_parts(&mut self, element: Kind, purpose: Use, id: &str) -> Result<Vec<usize>, String> {
        let Some(parts) = self.parts.get(id) else {
            return Ok(Vec::new());
        };
        let drawn = parts
            .iter()
            .copied()
            .filter(|part| purpose.draws(element, self.nodes[*part].kind))
            .collect();
        self.follow(parts.len())?;
        Ok(drawn)
    }

    fn count_drawn(
        &mut self,
        index: usize,
        reference_depth: usize,
        painted: &[Rc<Uses>],
    ) -> Result<Drawn, String> {
        let node = &mut self.nodes[index];
        if let Some(drawn) = node.drawn {
            return Ok(drawn);
        }
        // Programs cut a circle at different places, if they do.
        if node.is_being_counted {
            return Err("its parts refer to each other in a circle".to_owned());
        }
        if reference_depth > MAX_REFERENCE_DEPTH {
            return Err("its parts refer to each other too deeply".to_owned());
        }
        node.is_being_counted = true;
        let kind = node.kind;
        let own = Drawn {
            elements: 1 + node.letters,
            points: node.points,
        };
        let mut drawn = own;
        let uses = std::mem::take(&mut node.uses);
        for child in std::mem::take(&mut node.children) {
            let child = self.count_drawn(child, reference_depth, painted)?;
            drawn.elements = drawn.elements.saturating_add(child.elements);
            drawn.points = drawn.points.saturating_add(child.points);
        }
        self.follow(uses.len())?;
        for (purpose, id) in uses {
            if kind == Kind::Colors && purpose != Use::Link {
                continue;
            }
            for part in self.drawn_parts(kind, purpose, &id)? {
                let part = self.count_drawn(part, reference_depth + 1, painted)?;
                drawn.elements = drawn.elements.saturating_add(part.elements);
                drawn.points = drawn.points.saturating_add(part.points);
            }
        }
        if matches!(kind, Kind::Shape | Kind::Repeat) {
            self.follow(painted[index].len())?;
            // Text in text is a child with a count of its own.
            let own = if kind == Kind::Repeat { drawn } else { own };
            for (purpose, id) in painted[index].iter() {
                let times = if purpose.is_on_every_point() {
                    own.points.max(own.elements)
                } else {
                    own.elements
                };
                for part in self.drawn_parts(kind, *purpose, id)? {
                    let part = self.count_drawn(part, reference_depth + 1, painted)?;
                    drawn.elements = drawn
                        .elements
                        .saturating_add(part.elements.saturating_mul(times));
                    drawn.points = drawn
                        .points
                        .saturating_add(part.points.saturating_mul(times));
                }
            }
        }
        self.nodes[index].is_being_counted = false;
        self.nodes[index].drawn = Some(drawn);
        if drawn.elements > MAX_DRAWN {
            return Err("it repeats its parts too often".to_owned());
        }
        Ok(drawn)
    }
}

/// Whether every program takes this for a color, or for nothing to draw.
fn is_color_or_none(value: &str) -> bool {
    let is_hex = |digits: &str| {
        matches!(digits.len(), 3 | 6) && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
    };
    value.strip_prefix('#').is_some_and(is_hex)
        || matches!(
            value,
            "none"
                | "black"
                | "blue"
                | "brown"
                | "cyan"
                | "gold"
                | "gray"
                | "green"
                | "grey"
                | "lime"
                | "magenta"
                | "maroon"
                | "navy"
                | "olive"
                | "orange"
                | "pink"
                | "purple"
                | "red"
                | "silver"
                | "teal"
                | "white"
                | "yellow"
        )
}

/// The class, identifier or name that every element has for which a selector
/// is, in small letters, or nothing if that is not plain. It stands in the last
/// part, before any condition.
fn subject(selector: &str) -> Option<String> {
    let last = selector
        .trim()
        .rsplit(|ch: char| ch.is_ascii_whitespace() || ">+~".contains(ch))
        .next()?;
    let is_plain = |ch: char| ch.is_alphanumeric() || "-_.#*:".contains(ch);
    // Brackets and quotes can hold what looks like the end of a part.
    if selector.contains(['(', '[', '"', '\'', '|']) || !last.chars().all(is_plain) {
        return None;
    }
    let last = last.split(':').next()?;
    let start = last.find('.').or_else(|| last.find('#')).unwrap_or(0);
    let end = last[start..]
        .char_indices()
        .skip(1)
        .find(|(_, ch)| ".#*".contains(*ch))
        .map_or(last.len(), |(at, _)| start + at);
    Some(last[start..end].to_lowercase())
        .filter(|subject| !matches!(subject.as_str(), "" | "*" | "." | "#"))
}

/// Whether a rule may be for the first element, whose size is the canvas.
fn may_select_root(selector: &str) -> bool {
    // It has no parent, so that a name of another element rules it out. A
    // condition can hold anything, also what looks like the end of a name.
    selector.contains(['[', '(', ':', '"', '\''])
        || selector.split(',').any(|part| {
            let last = part
                .trim()
                .rsplit(|ch: char| ch.is_ascii_whitespace() || ">+~".contains(ch))
                .next()
                .unwrap_or_default();
            let name = last
                .split(|ch: char| !ch.is_alphanumeric() && ch != '-')
                .next()
                .unwrap_or_default();
            name.is_empty() || name.eq_ignore_ascii_case("svg")
        })
}

enum Link {
    None,
    /// An address that is not passed on.
    Missing,
    To(String),
}

/// Whether a property of CSS sets how large something is.
fn is_size(property: &str) -> bool {
    [
        "width",
        "height",
        "min-width",
        "min-height",
        "inline-size",
        "block-size",
        "min-inline-size",
        "min-block-size",
        "zoom",
    ]
    .iter()
    .any(|size| property.eq_ignore_ascii_case(size))
}

/// Whether every quote and bracket is closed. CSS ends a quote at the end of
/// the line, so that one is not closed. What is open would take in what
/// follows and give it another meaning.
fn is_closed(css: &str) -> bool {
    let mut quote = None;
    let mut open = Vec::new();
    for ch in css.chars() {
        match (quote, ch) {
            (Some(_), '\n' | '\r' | '\u{c}') => return false,
            (Some(mark), _) => {
                if mark == ch {
                    quote = None;
                }
            }
            (None, '"' | '\'') => quote = Some(ch),
            (None, '(' | '[' | '{') => open.push(ch),
            (None, ')') if open.pop() != Some('(') => return false,
            (None, ']') if open.pop() != Some('[') => return false,
            (None, '}') if open.pop() != Some('{') => return false,
            _ => {}
        }
    }
    quote.is_none() && open.is_empty()
}

/// Longest name of a part that a reference may have, in bytes. Every element
/// that the reference is for looks it up.
const MAX_REFERENCE_LENGTH: usize = 1_000;

/// Whether this can name a part of the image.
fn is_reference(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_REFERENCE_LENGTH
        && id
            .chars()
            .all(|ch| ch.is_alphanumeric() || "-_.:".contains(ch))
}

/// The parts of the image that a value refers to, or nothing if it could refer
/// to anything else. Only a function can, and a backslash can disguise one. The
/// second is the rest of the value in small letters, without the identifiers.
fn references(value: &str) -> Option<(Vec<&str>, String)> {
    if value.contains(['\\', '@', '{', '}', '<']) || value.contains("/*") || !is_closed(value) {
        return None;
    }
    let mut ids = Vec::new();
    let mut words = String::new();
    let mut quote = None;
    let mut name_start = 0;
    let mut skip_to = 0;
    for (at, ch) in value.char_indices() {
        if at < skip_to {
            continue;
        }
        if let Some(mark) = quote {
            if ch == mark {
                quote = None;
            }
            name_start = at + ch.len_utf8();
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => {
                let name = value[name_start..at].to_ascii_lowercase();
                if name == "url" {
                    let (address, _) = value[at + 1..].split_once(')')?;
                    let id = address.trim_matches([' ', '\t', '\n']);
                    let id = ['"', '\'']
                        .iter()
                        .find_map(|mark| id.strip_prefix(*mark)?.strip_suffix(*mark))
                        .unwrap_or(id)
                        .strip_prefix('#')
                        .filter(|id| is_reference(id))?;
                    ids.push(id);
                    words.push_str(&value[skip_to..at]);
                    skip_to = at + 1 + address.len() + 1;
                    name_start = skip_to;
                    continue;
                }
                if !name.is_empty() && !FUNCTIONS.contains(&name.as_str()) {
                    return None;
                }
            }
            _ if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || !ch.is_ascii() => {
                continue;
            }
            _ => {}
        }
        name_start = at + ch.len_utf8();
    }
    words.push_str(&value[skip_to.min(value.len())..]);
    words.make_ascii_lowercase();
    Some((ids, words))
}

/// CSS without comments and the marks that hide it from old programs.
fn without_comments(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut quote = None;
    let mut rest = source;
    while let Some(ch) = rest.chars().next() {
        if quote.is_none() {
            if let Some(comment) = rest.strip_prefix("/*") {
                output.push(' ');
                rest = comment.split_once("*/").map_or("", |(_, after)| after);
                continue;
            }
            if let Some(after) = rest
                .strip_prefix("<!--")
                .or_else(|| rest.strip_prefix("-->"))
            {
                rest = after;
                continue;
            }
        }
        match (quote, ch) {
            (None, '"' | '\'') => quote = Some(ch),
            // A line break ends a string that is not closed.
            (Some(_), '\n') => quote = None,
            (Some(mark), _) if mark == ch => quote = None,
            _ => {}
        }
        output.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    output
}

/// Split at a character that is not in quotes or parentheses.
fn split_outside(source: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut quote = None;
    let mut depth = 0usize;
    let mut start = 0;
    for (at, ch) in source.char_indices() {
        match (quote, ch) {
            (Some(mark), _) if mark == ch => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(ch),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, _) if ch == separator && depth == 0 => {
                parts.push(&source[start..at]);
                start = at + ch.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&source[start..]);
    parts.retain(|part| !part.trim().is_empty());
    parts
}

/// What stands before the braces of the first rule, what is in them if there
/// are any, and what follows the rule.
fn next_rule(source: &str) -> (&str, Option<&str>, &str) {
    let mut quote = None;
    let mut open: Option<usize> = None;
    let mut depth = 0usize;
    for (at, ch) in source.char_indices() {
        match (quote, ch) {
            (Some(mark), _) if mark == ch => quote = None,
            (Some(_), '\n') => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(ch),
            (None, ';') if open.is_none() => return (&source[..at], None, &source[at + 1..]),
            (None, '{') => {
                open.get_or_insert(at);
                depth += 1;
            }
            (None, '}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let (prelude, body) = match open {
                        Some(open) => (&source[..open], Some(&source[open + 1..at])),
                        None => (&source[..at], None),
                    };
                    return (prelude, body, &source[at + 1..]);
                }
            }
            _ => {}
        }
    }
    match open {
        // As in a browser, the end of the sheet closes the rule.
        Some(open) => (&source[..open], Some(&source[open + 1..]), ""),
        None => (source, None, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linear_time::assert_linear;
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write as _;
    use std::time::Duration;

    fn drawing(content: &str) -> Drawing {
        let source = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="20">{content}</svg>"#
        );
        rewritten(source.as_bytes()).unwrap_or_else(|error| panic!("{content}: {error}"))
    }

    fn problem(content: &str) -> String {
        rewritten(content.as_bytes()).expect_err(content)
    }

    /// What is inside the root.
    fn inner(content: &str) -> String {
        let markup = drawing(content).markup;
        let (_, inner) = markup.split_once('>').unwrap();
        inner.strip_suffix("</svg>").unwrap().to_owned()
    }

    const PNG: &[u8] = include_bytes!("../../tests/compat/pdf/writer/raster-swatch.png");

    #[test]
    fn what_only_draws_is_kept() {
        for source in [
            r##"<path d="M0 0L9,9z" fill="url(#g)" transform="translate(1 2) rotate(45)"></path>"##,
            r##"<use xlink:href="#part" x="3"></use>"##,
            r##"<a xlink:href="https://example.test/a?b=c"><text x="1">caf&amp;é &lt;x&gt;</text></a>"##,
            r##"<g style="fill:url(#g) red;font-family:'A; B';"></g>"##,
            r##"<g filter="blur(2px) url('#f')" xml:space="preserve" class="a b"></g>"##,
            "<style>.a > rect,#b{fill:url(#g);}\n</style>",
        ] {
            let source = source.replace("a > r", "a &gt; r");
            assert_eq!(inner(&source), source);
            assert_eq!(drawing(&source).left_out, 0, "{source}");
        }
        let image = format!("data:image/png;base64,{}", STANDARD.encode(PNG));
        let source = format!(r#"<image xlink:href="{image}" width="9"></image>"#);
        assert_eq!(inner(&source), source);
        // The names of the root and its prefixes do not matter.
        let prefixed = r#"<!DOCTYPE s:svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://host.example/x.dtd" [<!ENTITY ns "http://www.w3.org/2000/svg">]><s:svg xmlns:s="&ns;" viewBox="0 0 4 2"><s:g/></s:svg>"#;
        let markup = rewritten(prefixed.as_bytes()).unwrap().markup;
        assert!(markup.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(
            markup.ends_with(" viewBox=\"0 0 4 2\"><g></g></svg>"),
            "{markup}"
        );
        assert!(rewritten(b"<svg width='1' height='1'><rect/></svg>").is_ok());
    }

    /// Each of these names a file or a host, or holds a script.
    #[test]
    fn nothing_outside_the_image_is_named() {
        let hidden = "data:image/svg+xml;base64,PHN2Zy8+";
        for source in [
            r#"<image href="/etc/host.example"/>"#,
            r#"<image xlink:href="file:///host.example"/>"#,
            r#"<image xmlns:h="http://www.w3.org/1999/xlink" h:href="host.example"/>"#,
            r#"<image href="http://host.example/a.png"/>"#,
            r#"<image href="data:image/png;base64,aG9zdC5leGFtcGxl"/>"#,
            r#"<image href="data:text/plain,host.example"/>"#,
            r##"<use href="host.example#a"/>"##,
            r##"<use xlink:href="//host.example/a.svg#a"/>"##,
            r##"<linearGradient href="host.example#a"/>"##,
            r##"<filter><feImage href="host.example"/></filter>"##,
            r##"<textPath href="host.example#a"/>"##,
            r##"<rect fill="url(host.example#a)"/>"##,
            r##"<rect fill="URL( 'host.example#a' )"/>"##,
            r##"<rect fill="u\72l(host.example)"/>"##,
            r##"<rect fill="url/**/(host.example)"/>"##,
            r##"<rect fill="red url(#a) url(host.example)"/>"##,
            r##"<rect fill="rgb(url(host.example))"/>"##,
            r##"<rect fill="image-set('host.example' 1x)"/>"##,
            r##"<rect fill="url(#a"/><rect mask="host.example)"/>"##,
            r##"<g style="fill:url(host.example#a)"/>"##,
            r##"<g style="fill:url(host.exa/**/mple#a)"/>"##,
            r##"<g style="x:'&#10;;fill:url(host.example)"/>"##,
            r##"<style>@import "host.example";</style>"##,
            r##"<style>/* */@import url(host.example);rect{}</style>"##,
            r##"<style>@media all{rect{fill:url(host.example#a)}}</style>"##,
            r##"<style>rect{fill:url(host.example#a)}</style>"##,
            r##"<style>rect{fill:red}}@import url(host.example);</style>"##,
            r##"<style>rect{x:'}
                a{fill:url(host.example)}'}</style>"##,
            r##"<style>\@import "host.example";</style>"##,
            r##"<style><![CDATA[@import "host.example";]]></style>"##,
            r##"<style href="host.example"/>"##,
            r##"<foreignObject><p xmlns="http://www.w3.org/1999/xhtml">host.example</p></foreignObject>"##,
            r##"<foreignObject><img src="host.example"/></foreignObject>"##,
            r##"<tref href="host.example#a"/>"##,
        ] {
            let drawing = drawing(source);
            assert!(
                !drawing.markup.contains("host.example"),
                "{source}: {}",
                drawing.markup
            );
            assert!(!drawing.markup.contains("@import"), "{}", drawing.markup);
            assert!(drawing.left_out > 0, "{source}");
        }
        // These draw nothing where Pandoc is used, so there is nothing to say.
        for source in [
            "<script>host.example</script>",
            r#"<g onload="host.example"/>"#,
            r#"<g xml:base="http://host.example/"/>"#,
            r#"<a href="file:///host.example"><g/></a>"#,
            r#"<a href="javascript:host.example"><g/></a>"#,
            r#"<a href="http://a/'host.example"><g/></a>"#,
            r#"<x:include xmlns:x="http://www.w3.org/2001/XInclude" href="host.example"/>"#,
            r#"<g><set attributeName="href" to="host.example"/></g>"#,
            r#"<animate attributeName="href" values="host.example"/>"#,
            "<?xml-stylesheet href='host.example'?><g/><!-- host.example -->",
            r#"<style>@font-face{font-family:a;src:url(host.example)}</style>"#,
            r#"<metadata>host.example</metadata>"#,
            r#"<iframe src="host.example"/>"#,
        ] {
            let drawing = drawing(source);
            assert!(
                !drawing.markup.contains("host.example"),
                "{source}: {}",
                drawing.markup
            );
        }
        let nested = format!(r#"<image href="{hidden}"/>"#);
        assert_eq!(inner(&nested), "");
    }

    #[test]
    fn what_cannot_be_read_safely_is_refused() {
        for (source, message) in [
            ("", "not one element"),
            ("<svg/><svg/>", "not one element"),
            ("<html/>", "not svg"),
            (r#"<svg xmlns="http://host.example"/>"#, "not svg"),
            ("<svg><rect", "invalid XML"),
            ("<svg><g></svg>", "does not match"),
            (
                r#"<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///etc/passwd">]><svg>&x;</svg>"#,
                "unresolved entity",
            ),
            (
                r#"<!DOCTYPE svg [<!ENTITY a "aaaa&a;">]><svg>&a;</svg>"#,
                "entity expansion",
            ),
            (r#"<svg width="9000" height="9000"/>"#, "canvas"),
            (r#"<svg viewBox="0 0 1e9 1e9"/>"#, "canvas"),
            (
                r#"<svg width="calc(90000px)" height="1" viewBox="0 0 1 1"/>"#,
                "canvas",
            ),
            (
                r#"<svg width="90000vw" height="90000vh" viewBox="0 0 1 1"/>"#,
                "canvas",
            ),
            (
                r#"<svg width="9000000%" height="9000000%" viewBox="0 0 1 1"/>"#,
                "canvas",
            ),
            (r#"<svg width="-9000" height="9000"/>"#, "canvas"),
            (r#"<svg width="60000000" viewBox="0 0 1 1"/>"#, "canvas"),
            (
                r#"<svg height="90000" width="100%" viewBox="0 0 1 1"/>"#,
                "canvas",
            ),
            (r#"<svg viewBox="0 0 NaN 1"/>"#, "canvas"),
            (r#"<svg width="100in" height="100in"/>"#, "canvas"),
            (
                r#"<svg width="9000PX" height="9000Px" viewBox="0 0 1 1"/>"#,
                "canvas",
            ),
        ] {
            let problem = problem(source);
            assert!(problem.contains(message), "{source}: {problem}");
        }
        assert!(
            rewritten(b"\x1f\x8b\x08")
                .unwrap_err()
                .contains("compressed more than once")
        );
        assert!(rewritten(b"<svg>\xff</svg>").unwrap_err().contains("UTF-8"));
        let deep = format!("<svg>{}{}</svg>", "<g>".repeat(500), "</g>".repeat(500));
        assert!(problem(&deep).contains("deeper"));
        let mut large = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        large.extend([0, 0, 64, 0, 0, 0, 64, 0]);
        let image = format!(
            r#"<image href="data:image/png;base64,{}"/>"#,
            STANDARD.encode(large)
        );
        assert!(rewritten(format!("<svg>{image}</svg>").as_bytes()).is_ok());
        assert!(problem(&format!("<svg>{image}{image}</svg>")).contains("pixels"));
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn compressed_images_are_unpacked_whole_or_refused() {
        let source = b"<svg><rect width='1' height='1'/></svg>";
        let packed = gzip(source);
        assert_eq!(unpacked(&packed, source.len() as u64).unwrap(), source);
        let error = unpacked(&packed, source.len() as u64 - 1).unwrap_err();
        assert!(error.contains("unpacks to more"), "{error}");
        // Cut anywhere, it is never taken for the whole.
        for end in 1..packed.len() {
            assert!(unpacked(&packed[..end], 1 << 20).is_err(), "{end}");
        }
        // The checksum and the size stand at the end.
        for at in packed.len() - 8..packed.len() {
            let mut damaged = packed.clone();
            damaged[at] ^= 1;
            let error = unpacked(&damaged, 1 << 20).unwrap_err();
            assert!(error.contains("damaged"), "{error}");
        }
        for trailing in [&b"<svg/>"[..], b"\0", b"\n", b"\x1f"] {
            let error = unpacked(&[&packed, trailing].concat(), 1 << 20).unwrap_err();
            assert!(error.contains("other data"), "{error}");
        }
        assert!(unpacked(&[&packed[..], b"\x1f\x8b"].concat(), 1 << 20).is_err());
        // What is compressed twice is unpacked once and then refused.
        let nested = unpacked(&gzip(&packed), 1 << 20).unwrap();
        let error = rewritten(&nested).unwrap_err();
        assert!(error.contains("more than once"), "{error}");
    }

    #[test]
    fn all_members_of_a_compressed_image_are_checked_together() {
        let (start, end) = (gzip(b"<svg><script>1</script>"), gzip(b"<rect/></svg>"));
        let both = [&start[..], &end[..]].concat();
        let source = unpacked(&both, 36).unwrap();
        assert_eq!(source, b"<svg><script>1</script><rect/></svg>");
        assert!(!rewritten(&source).unwrap().markup.contains("script"));
        // The limit is for all of them.
        assert!(unpacked(&both, 35).unwrap_err().contains("unpacks to more"));
        // A second image after the first one is not passed over.
        let image = gzip(b"<svg/>");
        let two = unpacked(&image.repeat(2), 1 << 20).unwrap();
        assert!(rewritten(&two).unwrap_err().contains("not one element"));
        let empty = gzip(b"");
        assert!(unpacked(&empty.repeat(MAX_GZIP_MEMBERS), 0).is_ok());
        let error = unpacked(&empty.repeat(MAX_GZIP_MEMBERS + 1), 0).unwrap_err();
        assert!(error.contains("compressed parts"), "{error}");
    }

    #[test]
    fn a_small_file_does_not_unpack_beyond_the_limit() {
        let mut packed = gzip(&vec![b' '; 64 << 20]);
        assert!(packed.len() < 1 << 17);
        // Who reads to the end finds the wrong checksum instead.
        let checksum = packed.len() - 8;
        packed[checksum] ^= 1;
        assert!(unpacked(&packed, 1 << 27).unwrap_err().contains("damaged"));
        let error = unpacked(&packed, 1 << 20).unwrap_err();
        assert!(error.contains("1048576 bytes"), "{error}");
    }

    #[test]
    fn an_element_with_far_too_many_attributes_is_refused() {
        for attribute in [" a=''", " xmlns:a='u'"] {
            let source = |count: usize| format!("<svg><g{}/></svg>", attribute.repeat(count));
            assert!(rewritten(source(MAX_READ_ATTRIBUTES).as_bytes()).is_ok());
            assert!(problem(&source(MAX_READ_ATTRIBUTES + 1)).contains("attributes"));
            // What follows the limit is not read, so nobody sees that the tag
            // has no end. Text before it does not hide it.
            let open = source(MAX_READ_ATTRIBUTES + 1).replace("<g", "x<g");
            let open = open.trim_end_matches("/></svg>");
            assert!(problem(open).contains("more than 1000 attributes"));
        }
        // Quotes elsewhere are no attributes.
        let quotes = "''".repeat(MAX_READ_ATTRIBUTES + 1);
        for part in [
            format!("<g a=\"{quotes}\"/>"),
            format!("<g/>{quotes}"),
            format!("<!--<g {quotes}-->"),
            format!("<style><![CDATA[<g {quotes}]]></style>"),
        ] {
            let result = rewritten(format!("<svg>{part}</svg>").as_bytes());
            assert!(result.is_ok(), "{part:.40}: {result:?}");
        }
    }

    #[test]
    fn unpacking_takes_linear_time() {
        assert_linear("gzip", 1 << 22, Duration::from_secs(2), |size| {
            for bytes in [
                gzip(&vec![b' '; size]),
                gzip(b"").repeat(size / 20),
                b"\x1f\x8b\x08\x08\0\0\0\0\0\0"
                    .iter()
                    .copied()
                    .chain(std::iter::repeat_n(b'a', size))
                    .collect(),
            ] {
                let _ = unpacked(&bytes, size as u64);
            }
        });
    }

    /// Ten uses of ten uses and so on would take for ever to draw.
    #[test]
    fn parts_that_repeat_each_other_are_counted() {
        let nested = |open: &str, close: &str, levels: usize| {
            let mut source = "<svg><g id='p0'><rect/></g>".to_owned();
            for level in 1..=levels {
                let name = format!("p{}", level - 1);
                source += &format!("<g id='p{level}'>");
                source += &format!("{open}{name}{close}").repeat(10);
                source += "</g>";
            }
            source + "</svg>"
        };
        for (open, close) in [
            ("<use href='#", "'/>"),
            ("<rect fill='url(#", ")'/>"),
            ("<g style='mask:url(#", ")'/>"),
        ] {
            // Only a pattern or a gradient can fill something.
            let image = |levels| {
                let image = nested(open, close, levels);
                if open.contains("fill") {
                    image
                        .replace("<g ", "<pattern ")
                        .replace("</g>", "</pattern>")
                } else {
                    image
                }
            };
            assert!(rewritten(image(3).as_bytes()).is_ok(), "{open}");
            assert!(problem(&image(9)).contains("too often"));
            assert!(problem(&image(5000)).contains("too"));
        }
        // The same through classes, also when the rules come last.
        let mut source = "<svg><g id='p0'/>".to_owned();
        let mut rules = String::new();
        for level in 1..9 {
            source += &format!("<g id='p{level}'>");
            source += &format!("<g class='x c{level}'/>").repeat(10);
            source += "</g>";
            rules += &format!("g.c{level}{{clip-path:url(#p{})}}", level - 1);
        }
        assert!(problem(&format!("{source}<style>{rules}</style></svg>")).contains("too often"));
        // The class that counts need not be the first of a selector.
        let nested_rules = rules.replace("g.c", ".r .c");
        let nested_source = source.replacen("<svg", "<svg class='r'", 1);
        assert!(
            problem(&format!(
                "{nested_source}<style>{nested_rules}</style></svg>"
            ))
            .contains("too often")
        );
        // Children inherit these.
        let line = format!("<path d='{}'/>", "1 ".repeat(50_000));
        let marker = "<marker id='m'>".to_owned() + &"<g/>".repeat(20) + "</marker>";
        for group in [
            "<g style='marker-mid:url(#m)'>",
            "<g marker='url(#m)'>",
            "<style>g{marker-mid:url(#m)}</style><g>",
        ] {
            let source = format!("<svg>{marker}{group}{line}</g></svg>");
            assert!(problem(&source).contains("too often"), "{group}");
        }
        let children = "<rect/>".repeat(40_000);
        let pattern = marker.replace("marker", "pattern");
        let source = format!("<svg>{pattern}<g fill='url(#m)'>{children}</g></svg>");
        assert!(problem(&source).contains("too often"));
        let points = "1 ".repeat(100_000);
        let marker = format!(
            "<svg><marker id='m'><g/><g/><g/><g/></marker><path marker-mid='url(#m)' d='{points}'/></svg>"
        );
        assert!(problem(&marker).contains("too often"));
    }

    /// A program can ignore a value or a rule, or bring inheritance back in
    /// many ways. None of them may lower the count.
    #[test]
    fn what_looks_like_an_end_of_inheritance_does_not_lower_the_count() {
        let rects = "<rect/>".repeat(2_000);
        let pattern = format!("<pattern id='p' fill='none'>{rects}</pattern>");
        let paths = |path: &str| path.repeat(2_000);
        for (before, path) in [
            ("", "<path fill='bogus'/>"),
            ("", "<path fill='none' style='fill:inherit'/>"),
            ("", "<path fill='none' style='FILL:unset'/>"),
            ("<style>path{fill:inherit}</style>", "<path fill='none'/>"),
            ("<style>x{fill:var(--a)}</style>", "<path fill='none'/>"),
            ("", "<path FILL='none'/>"),
            ("", "<path fill=' none'/>"),
            ("", "<path fill='#12345'/>"),
            ("", "<path style='fill:none'/>"),
            ("", "<a/>"),
        ] {
            // The pattern would inherit itself if that is not switched off.
            let source = format!(
                "<svg>{before}{pattern}<g fill='url(#p)'>{}</g></svg>",
                paths(path)
            );
            assert!(problem(&source).contains("too often"), "{before}{path}");
        }
        let plain = format!(
            "<svg>{pattern}<g fill='url(#p)'>{}</g></svg>",
            paths("<path fill='none'/>")
        );
        assert!(rewritten(plain.as_bytes()).is_ok());
        for text in [
            paths("<a>x</a>"),
            "x".repeat(2_000),
            paths("<tspan>x</tspan>"),
        ] {
            let source = format!("<svg>{pattern}<text fill='url(#p)'>{text}</text></svg>");
            assert!(problem(&source).contains("too often"));
        }
        // CSS splits neither the selector nor the class at such a space.
        let source = format!(
            "<svg><style>.a&#xA0;b{{fill:url(#p)}}</style>{pattern}{}</svg>",
            paths("<path class='a&#xA0;b'/>")
        );
        let ruled = rewritten(source.as_bytes()).unwrap();
        assert!(!ruled.markup.contains("fill:") && ruled.left_out == 1);
        for style in [
            "all:unset",
            "mask-image:inherit",
            "background:url(#p)",
            "fill:context-fill",
            "stroke:Context-Stroke",
        ] {
            let source = format!("<svg>{pattern}<g style='{style}'/></svg>");
            let drawing = rewritten(source.as_bytes()).unwrap();
            assert!(
                !drawing.markup.contains(style) && drawing.left_out == 1,
                "{style}"
            );
        }
        let marker = "<marker id='m'><path fill='context-stroke'/></marker>";
        assert_eq!(drawing(marker).left_out, 0);
        let text = r#"<text style="shape-inside:url(#r);">x</text>"#;
        assert_eq!(inner(text), text);
        let named = r#"<g mask="url(#inherited-shadow)"></g>"#;
        assert_eq!(inner(named), named);
    }

    /// The inputs of the fourth review.
    #[test]
    fn markers_and_classes_are_counted_as_programs_read_them() {
        let rects = "<rect/>".repeat(2_000);
        let marker = format!("<marker id='m' marker-mid='none'>{rects}</marker>");
        for (group, path) in [
            (
                "marker-mid='url(#m)'",
                "<path marker-mid='red' d='M0 0h1h1'/>",
            ),
            (
                "marker-mid='url(#m)'",
                "<path marker-mid='#123' d='M0 0h1h1'/>",
            ),
            (
                "marker-mid='url(#m)'",
                "<path marker-mid='none' style='marker:inherit' d='M0 0h1h1'/>",
            ),
            (
                "style='marker:url(#m)'",
                "<path marker='none' d='M0 0h1h1'/>",
            ),
        ] {
            let source = format!("<svg>{marker}<g {group}>{}</g></svg>", path.repeat(2_000));
            let problem = problem(&source);
            assert!(
                problem.contains("too often") || problem.contains("circle"),
                "{path}"
            );
        }
        let pattern = format!("<pattern id='p'>{rects}</pattern>");
        for between in [
            "&#x85;", "&#xB;", "&#xA0;", " ", "&#x2003;", "&#xFFFE;", "&#xFFFF;",
        ] {
            let path = format!("<path class='a{between}b'/>").repeat(2_000);
            let source = format!("<svg><style>.b{{fill:url(#p)}}</style>{pattern}{path}</svg>");
            assert!(problem(&source).contains("too often"), "{between}");
        }
        for source in [
            "<svg viewBox='0&#x85;0 90000 90000'/>",
            "<svg viewBox='0&#xA0;0 90000 90000'/>",
            "<svg viewBox='0&#xFFFE;0 90000 90000'/>",
            "<svg viewBox='0-0 90000 90000'/>",
            "<svg viewBox='0 0 9'/>",
            "<svg width='1&#xA0;' height='1' viewBox='0 0 9 9'/>",
        ] {
            assert!(problem(source).contains("canvas"), "{source}");
        }
    }

    /// The space between elements is not drawn.
    #[test]
    fn large_indented_drawings_are_accepted() {
        let path = "\n        <path d=\"M0 0h9\"/>".repeat(50_000);
        let points = "\n    <g>\n        <use href=\"#dot\" x=\"1\"/>\n    </g>".repeat(50_000);
        for source in [
            format!("<svg><g>{path}\n</g></svg>"),
            format!("<svg>\n  <defs><path id=\"dot\"/></defs>{points}\n</svg>"),
        ] {
            let (drawing, count) = counted(source.as_bytes()).unwrap();
            assert!(count < 250_000 && drawing.left_out == 0, "{count}");
        }
    }

    #[test]
    fn warnings_are_only_for_what_changes_the_drawing() {
        for kept in [
            "<path clip-rule=\"inherit\"></path>",
            "<g style=\"color-interpolation-filters:inherit;\"></g>",
        ] {
            assert_eq!(inner(kept), kept);
            assert_eq!(drawing(kept).left_out, 0);
        }
        let long = format!("<g fill=\"url(#{})\"></g>", "a".repeat(1_000));
        assert_eq!(inner(&long), long);
        let longer = format!("<g fill=\"url(#{})\"></g>", "a".repeat(1_001));
        assert_eq!(
            (inner(&longer).as_str(), drawing(&longer).left_out),
            ("<g></g>", 1)
        );
        let rule = "<style>[id='i']{fill:red}</style><rect id='i'/><rect id='i'/>";
        assert_eq!(drawing(rule).left_out, 1);
    }

    /// The first element with an identifier has it, except that a gradient and
    /// a path may share one.
    #[test]
    fn an_identifier_names_one_part() {
        let twice = "<symbol id='i'><path/></symbol><g id='i'><use href='#i'/></g>";
        let markup = inner(twice);
        assert_eq!(markup.matches("id=").count(), 1, "{markup}");
        assert_eq!(drawing(twice).left_out, 0);
        let styled = format!("<style>#i{{fill:red}}</style>{twice}");
        assert_eq!(drawing(&styled).left_out, 1);
        let shared = "<path id='i' fill='url(#i)'/><linearGradient id='i'/>";
        assert_eq!(inner(shared).matches("id=").count(), 2);
    }

    /// An element of a random image, for a renderer that is written without
    /// the code above.
    #[derive(Default)]
    struct Item {
        name: &'static str,
        id: String,
        /// Two classes and what stands between them.
        classes: [usize; 2],
        between: &'static str,
        attributes: Vec<(usize, &'static str)>,
        style: Vec<(usize, &'static str)>,
        letters: usize,
        points: usize,
        target: &'static str,
        parent: usize,
        children: Vec<usize>,
    }

    const PROPERTIES: [&str; 5] = ["fill", "stroke", "marker-mid", "mask", "marker"];
    /// The values of an element for these. The last one is short for the third.
    type Values = [&'static str; 4];

    struct Renderer {
        items: Vec<Item>,
        rules: Vec<(&'static str, usize, &'static str)>,
        budget: u64,
        depth: usize,
    }

    impl Renderer {
        fn matches(&self, selector: &str, index: usize) -> bool {
            let item = &self.items[index];
            let has_class = |class: usize| item.classes.contains(&class);
            let mut above = index;
            let mut is_in_group = false;
            while above != 0 {
                above = self.items[above].parent;
                is_in_group |= self.items[above].name == "g";
            }
            match selector {
                "*" => true,
                ".c1" => has_class(1),
                "g .c2" => is_in_group && has_class(2),
                "rect" | "path" | "g" | "text" => item.name == selector,
                "g>path" => item.name == "path" && self.items[item.parent].name == "g",
                ":not(.c1)" => !has_class(1),
                "path:not(.c2)" => item.name == "path" && !has_class(2),
                "svg" => index == 0,
                _ => unreachable!("{selector}"),
            }
        }

        /// The values of an element. The last rule wins, and a style wins over
        /// every rule.
        fn values(&self, index: usize, outer: &Values) -> Values {
            let item = &self.items[index];
            let mut values = *outer;
            for (property, value) in values.iter_mut().enumerate() {
                let is_inherited = property != 3;
                let outer = *value;
                if !is_inherited {
                    *value = "none";
                }
                let rules = self.rules.iter();
                let rules = rules.filter(|(selector, ..)| self.matches(selector, index));
                // The short property is none of the attributes.
                let given = (item.attributes.iter().copied())
                    .filter(|(given, _)| *given != 4)
                    .chain(rules.map(|(_, property, value)| (*property, *value)))
                    .chain(item.style.iter().copied())
                    .filter(|(given, _)| *given == property || *given == 4 && property == 2);
                for (_, given) in given {
                    match given {
                        "bogus" => {}
                        // A color is no marker.
                        "red" if property == 2 => {}
                        // The filter leaves this out for a mask.
                        "inherit" if !is_inherited => {}
                        "inherit" => *value = outer,
                        "unset" if is_inherited => *value = outer,
                        "unset" => *value = "none",
                        _ => *value = given,
                    }
                }
            }
            values
        }

        fn values_in_document(&self, index: usize) -> Values {
            if index == 0 {
                return self.values(0, &["none"; 4]);
            }
            let outer = self.values_in_document(self.items[index].parent);
            self.values(index, &outer)
        }

        /// Draw a part that `url(#id)` or `#id` names. Nothing if there is no
        /// end of it.
        fn part(&mut self, reference: &str, outer: Option<&Values>) -> Option<u64> {
            let Some((_, id)) = reference.split_once('#') else {
                return Some(0);
            };
            let id = id.trim_end_matches(')');
            let Some(index) = self.items.iter().position(|item| item.id == id) else {
                return Some(0);
            };
            // A part can hold itself with other values, and that ends.
            if self.depth > 40 {
                return None;
            }
            self.depth += 1;
            let own;
            let outer = match outer {
                Some(outer) => outer,
                None => {
                    own = self.values_in_document(self.items[index].parent);
                    &own
                }
            };
            let drawn = self.draw(index, outer);
            self.depth -= 1;
            drawn
        }

        /// How many elements are drawn for an element.
        fn draw(&mut self, index: usize, outer: &Values) -> Option<u64> {
            self.budget = self.budget.checked_sub(1)?;
            let values = self.values(index, outer);
            let mut drawn = 1 + self.part(values[3], None)?;
            let item = &self.items[index];
            let (name, target, points) = (item.name, item.target, item.points);
            let paints = match name {
                "rect" | "path" => 1,
                "text" | "tspan" | "a" => item.letters,
                _ => 0,
            };
            for _ in 0..paints {
                drawn += self.part(values[0], None)? + self.part(values[1], None)?;
            }
            for _ in 0..points {
                drawn += self.part(values[2], None)?;
            }
            for child in self.items[index].children.clone() {
                let is_part = matches!(
                    self.items[child].name,
                    "pattern" | "marker" | "mask" | "symbol" | "style"
                );
                if !is_part {
                    drawn += self.draw(child, &values)?;
                }
            }
            if name == "use" {
                drawn += self.part(target, Some(&values))?;
            }
            Some(drawn)
        }
    }

    fn write_item(items: &[Item], index: usize, output: &mut String) {
        let item = &items[index];
        *output += &format!(
            "<{} class='c{}{}c{}'",
            item.name, item.classes[0], item.between, item.classes[1]
        );
        if !item.id.is_empty() {
            *output += &format!(" id='{}'", item.id);
        }
        for (property, value) in &item.attributes {
            *output += &format!(" {}='{value}'", PROPERTIES[*property]);
        }
        if !item.style.is_empty() {
            *output += " style='";
            for (property, value) in &item.style {
                *output += &format!("{}:{value};", PROPERTIES[*property]);
            }
            *output += "'";
        }
        if item.points > 0 {
            *output += &format!(" d='M0 0{}'", "h1".repeat(item.points - 1));
        }
        if !item.target.is_empty() {
            *output += &format!(" href='{}'", item.target);
        }
        *output += &format!(">{}", "x".repeat(item.letters));
        for child in &item.children {
            write_item(items, *child, output);
        }
        *output += &format!("</{}>", item.name);
    }

    /// The count is never lower than what a renderer draws.
    #[test]
    fn no_image_draws_more_than_is_counted() {
        const VALUES: [&[&str]; 5] = [
            &[
                "none", "red", "#123", "bogus", "inherit", "unset", "url(#p0)", "url(#p1)",
                "url(#p2)",
            ],
            &["none", "red", "bogus", "inherit", "url(#p0)", "url(#p2)"],
            &["none", "red", "bogus", "inherit", "url(#m0)", "url(#m1)"],
            &["none", "bogus", "inherit", "unset", "url(#k0)", "url(#k1)"],
            &["none", "red", "inherit", "unset", "url(#m0)", "url(#m1)"],
        ];
        const SELECTORS: &[&str] = &[
            "*",
            ".c1",
            "g .c2",
            "rect",
            "path",
            "g",
            "text",
            "g>path",
            ":not(.c1)",
            "path:not(.c2)",
            "svg",
        ];
        const PARTS: &[(&str, &str)] = &[
            ("pattern", "p0"),
            ("pattern", "p1"),
            ("pattern", "p2"),
            ("marker", "m0"),
            ("marker", "m1"),
            ("mask", "k0"),
            ("mask", "k1"),
            ("symbol", "s0"),
            ("symbol", "s1"),
        ];
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut below = |limit: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % limit as u64) as usize
        };
        let (mut accepted, mut repeated) = (0, 0);
        for round in 0..12_000 {
            let mut items = vec![Item {
                name: "svg",
                ..Item::default()
            }];
            let count = 8 + below(24);
            let mut parts = PARTS.iter().filter(|_| below(2) == 0).collect::<Vec<_>>();
            // Few references, or nearly every image would have a circle.
            let density = 2 + below(8);
            for index in 1..=count {
                let mut item = Item {
                    classes: [below(3), below(3)],
                    between: [" ", "&#x85;", "&#xB;", "&#xA0;"][below(4)],
                    ..Item::default()
                };
                if let Some((name, id)) = parts.pop() {
                    (item.name, item.id) = (name, (*id).to_owned());
                } else {
                    item.name = ["rect", "path", "g", "text", "tspan", "a", "use"][below(7)];
                }
                match item.name {
                    "path" => item.points = 1 + below(5),
                    "text" | "tspan" | "a" => item.letters = below(4),
                    "use" => item.target = ["#s0", "#s1"][below(2)],
                    _ => {}
                }
                let mut given = |list: &mut Vec<_>| {
                    for property in 0..5 {
                        if below(density) == 0 {
                            list.push((property, VALUES[property][below(VALUES[property].len())]));
                        }
                    }
                };
                given(&mut item.attributes);
                if index % 3 == 0 {
                    given(&mut item.style);
                }
                item.parent = below(index);
                items[item.parent].children.push(index);
                items.push(item);
            }
            let mut rules: Vec<_> = (0..below(4))
                .map(|_| {
                    let property = below(5);
                    let values = VALUES[property];
                    (
                        SELECTORS[below(SELECTORS.len())],
                        property,
                        values[below(values.len())],
                    )
                })
                .collect();
            // Every other image is about one part that switches itself off, and
            // many equal shapes that get it in one of many ways.
            if round % 2 == 0 {
                let property = below(3);
                let (part, id, reference) = if property == 2 {
                    ("marker", "m0", "url(#m0)")
                } else {
                    ("pattern", "p0", "url(#p0)")
                };
                let mut any = |property: usize| {
                    let given = if property == 2 && below(2) == 0 {
                        4
                    } else {
                        property
                    };
                    (given, VALUES[given][below(VALUES[given].len())])
                };
                let (attribute, style) = (any(property), any(property));
                let (inner, last) = (any(property), any(property));
                let ways = below(16);
                let between = [" ", "&#x85;", "&#xB;", "&#xA0;"][below(4)];
                items = vec![Item {
                    name: "svg",
                    ..Item::default()
                }];
                if ways & 1 == 0 {
                    items[0].attributes.push((property, reference));
                    rules.clear();
                } else {
                    rules = vec![([".c1", "path", ":not(.c1)"][below(3)], property, reference)];
                }
                if ways & 2 == 0 {
                    rules.push((["path", ".c1", "*"][below(3)], last.0, last.1));
                }
                let mut add = |item: Item| {
                    let (index, parent) = (items.len(), item.parent);
                    items[parent].children.push(index);
                    items.push(item);
                };
                add(Item {
                    name: part,
                    id: id.to_owned(),
                    attributes: vec![(property, "none")],
                    ..Item::default()
                });
                for _ in 0..12 {
                    add(Item {
                        name: "g",
                        parent: 1,
                        ..Item::default()
                    });
                }
                for _ in 0..12 {
                    add(Item {
                        name: "path",
                        classes: [0, below(2)],
                        between,
                        points: 3,
                        attributes: if ways & 4 == 0 {
                            vec![attribute]
                        } else {
                            vec![]
                        },
                        style: if ways & 8 == 0 {
                            vec![style, inner]
                        } else {
                            vec![]
                        },
                        ..Item::default()
                    });
                }
            }
            let mut sheet = String::new();
            for (selector, property, value) in &rules {
                sheet += &format!("{selector}{{{}:{value}}}", PROPERTIES[*property]);
            }
            let mut source = String::new();
            write_item(&items, 0, &mut source);
            let source = source.replacen('>', &format!("><style>{sheet}</style>"), 1);
            let mut renderer = Renderer {
                items,
                rules,
                budget: 20_000,
                depth: 0,
            };
            let size = renderer.items.len() as u64;
            let drawn = renderer.draw(0, &["none"; 4]);
            let counted = counted(source.as_bytes()).map(|(_, count)| count);
            match (drawn, &counted) {
                (_, Err(problem)) => {
                    assert!(
                        problem.contains("circle") || problem.contains("too"),
                        "{problem}"
                    );
                }
                (Some(drawn), Ok(count)) => {
                    assert!(
                        drawn <= *count,
                        "{drawn} are drawn, {count} counted: {source}"
                    );
                    accepted += 1;
                    repeated += usize::from(drawn > size);
                }
                (None, Ok(count)) => assert!(
                    renderer.budget == 0 && *count >= 20_000,
                    "a circle that was not found, {count} counted: {source}"
                ),
            }
        }
        assert!(
            accepted > 4_000 && repeated > 1_000,
            "{accepted} {repeated}"
        );
    }

    #[test]
    fn a_rule_is_for_what_its_last_part_names() {
        for (selector, expected) in [
            (".a", Some(".a")),
            (" rect.a.b ", Some(".a")),
            ("rect#i", Some("#i")),
            ("#i.a", Some(".a")),
            (".r > g .c:hover", Some(".c")),
            ("g rect", Some("rect")),
            ("rect:hover", Some("rect")),
            ("*.a", Some(".a")),
            (".r *", None),
            ("*", None),
            ("", None),
            (":root", None),
            (".a :not(.b)", None),
            ("[class='a .b']", None),
            ("s|rect", None),
            (".A:Hover", Some(".a")),
            ("rect$", None),
        ] {
            assert_eq!(subject(selector).as_deref(), expected, "{selector:?}");
        }
    }

    /// The deepest image that is accepted needs no more stack than there is.
    #[test]
    fn deep_parts_that_refer_to_each_other_fit_the_stack() {
        let mut source = "<svg><g id='p0'/>".to_owned();
        for level in 1..=MAX_REFERENCE_DEPTH {
            let (open, close) = ("<g>".repeat(120), "</g>".repeat(120));
            source += &format!(
                "<g id='p{level}'>{open}<use href='#p{}'/>{close}</g>",
                level - 1
            );
        }
        // The last part comes first, so that the count follows all of them.
        let first = format!("<svg><use href='#p{MAX_REFERENCE_DEPTH}'/>");
        let deepest = source.replacen("<svg>", &first, 1) + "</svg>";
        assert!(problem(&deepest).contains("too deeply"));
        let first = format!("<svg><use href='#p{}'/>", MAX_REFERENCE_DEPTH - 1);
        let accepted = source.replacen("<svg>", &first, 1) + "</svg>";
        assert!(rewritten(accepted.as_bytes()).is_ok());
    }

    /// What a program draws where parts refer to each other in a circle depends
    /// on where it stops, so no count of it is safe.
    #[test]
    fn circles_are_refused() {
        let rects = "<rect/>".repeat(6_000);
        let uses = "<use href='#b'/>".repeat(6_000);
        for source in [
            format!(
                "<svg><g id='a'>{rects}<use href='#b'/></g><g id='b'><use href='#a'/></g>{uses}</svg>"
            ),
            "<svg><g id='a'><use href='#a'/></g></svg>".to_owned(),
            "<svg><style>*{mask:url(#a)}</style><mask id='a'><g/></mask></svg>".to_owned(),
            "<svg fill='url(#a)'><pattern id='a'><rect/></pattern><rect/></svg>".to_owned(),
        ] {
            assert!(problem(&source).contains("circle"), "{source:.90}");
        }
        // A gradient is only colors, whatever it inherits. A rule is only for
        // what its last part names.
        for source in [
            "<svg class='r'><style>.r .c{clip-path:url(#a)}</style><clipPath id='a'><rect/></clipPath><g class='c'/></svg>",
            "<svg><style>g>g#b:hover,svg g.c.d{mask:url(#a)}</style><mask id='a'><g/></mask><g id='b'/></svg>",
            "<svg><style>g path{fill:url(#a)}</style><pattern id='a'><rect/></pattern><g><path/></g></svg>",
            "<svg fill='url(#a)'><linearGradient id='a'><stop/></linearGradient><rect/></svg>",
            "<svg><style>*{stroke:url(#a)}</style><radialGradient id='a'><stop/></radialGradient></svg>",
            "<svg fill='url(#a)'><pattern id='a'><rect fill='red'/></pattern><rect/></svg>",
            "<svg><g id='a'/><g id='a'><use href='#a'/></g></svg>",
            "<svg><path id='a' fill='url(#a)'/><linearGradient id='a'><stop/></linearGradient></svg>",
        ] {
            assert!(rewritten(source.as_bytes()).is_ok(), "{source}");
        }
    }

    /// The content of a pattern inherits from the elements around the pattern.
    #[test]
    fn inherited_references_are_counted_where_they_are_drawn() {
        let lines = |count: usize| "<path d='M0 0h1'/>".repeat(count);
        let part = |name: &str, id: &str, own: &str| {
            format!("<{name} id='{id}' {own}>{}</{name}>", lines(150))
        };
        // None of these parts draws itself.
        let source = format!(
            "<svg stroke='url(#b)' marker-start='url(#c)' marker-end='url(#d)'>{}{}{}{}</svg>",
            part("pattern", "b", "stroke='none'"),
            part("marker", "c", "stroke='red' marker-start='none'"),
            part(
                "marker",
                "d",
                "stroke='red' marker-start='none' marker-end='none'"
            ),
            lines(50)
        );
        assert!(problem(&source).contains("too often"));
        let mask = part("mask", "m", "");
        let children = "<g mask='inherit'/>".repeat(100);
        let source = format!("<svg>{mask}<g mask='url(#m)'>{children}</g></svg>");
        let drawing = rewritten(source.as_bytes()).unwrap();
        assert!(!drawing.markup.contains("inherit") && drawing.left_out == 100);
        for style in ["--p:url(#m)", "all:inherit", "clip-path:INHERIT"] {
            let source = format!("<svg>{mask}<g style='{style};mask:var(--p)'/></svg>");
            let drawing = rewritten(source.as_bytes()).unwrap();
            assert!(
                !drawing.markup.contains(style) && drawing.left_out == 1,
                "{style}"
            );
        }
        // Groups paint nothing themselves.
        let gradient = "<linearGradient id='g'><stop/><stop/></linearGradient>";
        let groups = format!("<g>{}</g>", lines(20)).repeat(1_000);
        let source = format!("<svg fill='url(#g)'>{gradient}{groups}</svg>");
        assert!(rewritten(source.as_bytes()).is_ok());
    }

    /// A selector list times a list of references grows faster than the image.
    #[test]
    fn many_selectors_with_many_references_are_refused_early() {
        let ids: String = (0..2_500).map(|id| format!("url(#i{id})")).collect();
        let classes: String = (0..2_500).map(|class| format!(".c{class},")).collect();
        let sheet = format!("<svg><style>{classes}a{{fill:{ids}}}</style></svg>");
        assert!(problem(&sheet).contains("too often"));
        let sheet = format!(
            "<svg><style>{}a{{fill:{ids}}}</style></svg>",
            ",".repeat(5_000)
        );
        assert!(problem(&sheet).contains("too often"));
        // The rules of one class, for many elements that have it.
        let rules = ".c{fill:url(#a)}".repeat(5_000);
        let elements = "<g class='c'/>".repeat(50_000);
        assert!(
            rewritten(format!("<svg><style>{rules}</style>{elements}</svg>").as_bytes()).is_ok()
        );
    }

    /// A quote or bracket that is not closed makes what follows mean something
    /// else than it did alone.
    #[test]
    fn nothing_open_is_left_in_a_stylesheet() {
        for sheet in [
            "rect{x:[}\na'b\n{x:\"'];fill:url(http://host.example/a#p);x:\"}",
            "a'b\n{x:\"';fill:url(http://host.example/a#p);x:\"}",
            "rect{x:[} g{x:\"];fill:url(http://host.example/a#p);x:\"}",
            "a[b{x:\"]{fill:url(http://host.example/a#p);x:\"}",
            "a(b{x:\"){fill:url(http://host.example/a#p);x:\"}",
            "rect{x:(]}g{x:\")];fill:url(http://host.example/a#p)\"}",
        ] {
            let source = format!("<style>{sheet}</style>");
            check_styles(&drawing(&source).markup, &source);
            assert!(drawing(&source).left_out > 0, "{sheet}");
        }
        let source = "<g fill='url(&#xA0;#a)'/>";
        assert_eq!(inner(source), "<g></g>");
    }

    /// Read CSS as its standard says, without the code above, and fail if
    /// anything in it names something outside or is left open.
    fn check_css(css: &str, source: &str) {
        let place = format!("{css:?} from {source:?}");
        let mut open = Vec::new();
        let mut rest = css;
        while let Some(ch) = rest.chars().next() {
            let after = &rest[ch.len_utf8()..];
            let is_name = |ch: char| ch.is_alphanumeric() || "-_".contains(ch) || !ch.is_ascii();
            rest = match ch {
                '"' | '\'' => {
                    let end = after
                        .find([ch, '\n'])
                        .unwrap_or_else(|| panic!("an open string in {place}"));
                    if after[end..].starts_with('\n') {
                        panic!("a broken string in {place}");
                    }
                    &after[end + 1..]
                }
                '\\' => panic!("a backslash in {place}"),
                '@' => panic!("an at-rule in {place}"),
                '/' if after.starts_with('*') => panic!("a comment in {place}"),
                '(' | '[' | '{' => {
                    open.push(ch);
                    after
                }
                ')' | ']' | '}' => {
                    let expected = match ch {
                        ')' => '(',
                        ']' => '[',
                        _ => '{',
                    };
                    if open.pop() != Some(expected) {
                        panic!("a bracket out of place in {place}");
                    }
                    after
                }
                _ if is_name(ch) => {
                    let end = rest.find(|ch| !is_name(ch)).unwrap_or(rest.len());
                    let (name, after) = rest.split_at(end);
                    if name.eq_ignore_ascii_case("url") && after.starts_with('(') {
                        let address = after[1..].trim_start_matches([' ', '\t', '\n']);
                        let address = address.strip_prefix(['"', '\'']).unwrap_or(address);
                        if !address.starts_with('#') {
                            panic!("an address in {place}");
                        }
                    }
                    after
                }
                _ => after,
            };
        }
        if !open.is_empty() {
            panic!("an open bracket in {place}");
        }
    }

    /// Check every style of an image.
    fn check_styles(markup: &str, source: &str) {
        let mut open: Vec<Content> = xml_tree::parse(markup, LIMITS).unwrap();
        while let Some(part) = open.pop() {
            let Content::Element(element) = part else {
                continue;
            };
            for (name, value) in &element.attributes {
                match name.as_str() {
                    "xlink:href" => assert!(value.starts_with('#'), "{source:?}: {markup:?}"),
                    "id" | "class" => {}
                    _ => check_css(value, source),
                }
            }
            if element.name == "style" {
                check_css(&element.text(), source);
            }
            open.extend(element.children);
        }
    }

    /// The limit holds for the size that CSS gives the canvas, too.
    #[test]
    fn styles_do_not_change_the_canvas() {
        for source in [
            "<svg width='1' height='1' style='WIDTH:90000px;height:90000px;color:red'/>",
            "<svg width='1' height='1'><style>svg{width:90000px;color:red}</style></svg>",
            "<svg width='1' height='1'><style>a,* {height:90000px;color:red}</style></svg>",
            "<svg width='1' height='1' id='a'><style>#a{min-width:90000px;color:red}</style></svg>",
            "<svg width='1' height='1' class='x y'><style>svg[class='x y']{width:90000px;color:red}</style></svg>",
            "<svg width='1' height='1'><style>svg:not(g > b){width:90000px;color:red}</style></svg>",
            "<svg width='10em' height='1ex' style='font-size:90000px;color:red'/>",
            "<svg width='1em' height='1'><style>svg{font:90000px serif;color:red}</style></svg>",
            "<svg width='1rem' height='1' font-size='90000' style='color:red'/>",
            "<svg width='1' height='1' style='color:red'><style>#a&#xA0;b{width:90000px}</style></svg>",
        ] {
            let drawing = rewritten(source.as_bytes()).unwrap();
            assert!(!drawing.markup.contains("90000"), "{}", drawing.markup);
            assert!(drawing.markup.contains("color:red;"), "{}", drawing.markup);
            assert!(drawing.left_out > 0);
        }
        let kept = "<style>rect,g circle{width:90px;}\n</style>";
        assert_eq!(inner(kept), kept);
    }

    #[test]
    fn no_visible_part_is_lost_in_silence() {
        let both = "<svg><s:rect xmlns:s='http://www.w3.org/2000/svg' width='1'/></svg>";
        let markup = rewritten(both.as_bytes()).unwrap().markup;
        assert!(markup.contains("<rect width=\"1\">"), "{markup}");
        let sheet = "<style>@namespace s url(http://www.w3.org/2000/svg);s|rect{fill:red}</style>";
        assert_eq!(drawing(sheet).left_out, 1);
        let attributes: String = (0..200).map(|at| format!(" a{at}='1'")).collect();
        let source = format!("<rect{attributes} fill='red'/>");
        assert!(drawing(&source).left_out > 0);
    }

    #[test]
    fn long_images_take_linear_time() {
        let shapes: &[(&str, &str, &str)] = &[
            ("elements", "<rect fill='url(#a)' class='a b'/>", ""),
            ("rules", "", ".a{fill:url(#a)}"),
            ("open rules", "", "a{"),
            ("quotes", "", "'"),
            ("comments", "", "/*"),
            ("urls", "", "url("),
            ("classes", "<g class='a a a a a a a a a a a a a a'/>", ""),
            ("selectors", "", ","),
            ("identifiers", "<g id='a' mask='url(#a)'/>", ""),
            ("brackets", "", "["),
            (
                "markers",
                "<path marker='url(#a)url(#b)url(#c)' d='1 2 3'/>",
                "",
            ),
            ("text", "x &lt; y", ""),
        ];
        for (name, part, rule) in shapes {
            assert_linear(name, 1 << 18, Duration::from_secs(10), |size| {
                let repeated = |text: &str| text.repeat(size / text.len().max(1));
                let source = format!(
                    "<svg><g id='a'/><style>{}</style><g style=\"x:{}\"/>{}</svg>",
                    repeated(rule),
                    repeated(rule),
                    repeated(part)
                );
                let _ = rewritten(source.as_bytes());
            });
        }
        assert_linear("namespaces", 1 << 20, Duration::from_secs(4), |size| {
            let names: String = (0..500).map(|at| format!(" xmlns:n{at}='u'")).collect();
            let element = format!("<g{names} xmlns:z='v'{}/>", " z:x=''".repeat(499));
            let elements = element.repeat(size / element.len());
            assert!(rewritten(format!("<svg>{elements}</svg>").as_bytes()).is_ok());
        });
        // One long name, and many elements that a rule or the name is for.
        assert_linear("long names", 1 << 20, Duration::from_secs(2), |size| {
            let (name, rects) = ("a".repeat(size / 2), "<rect/>".repeat(size / 14));
            for start in [
                format!("<style>rect{{fill:url(#{name})}}</style>"),
                format!("<g fill='url(#{name})'/><g id='{name}' class='{name}'/>"),
                format!("<style>.{name},#{name},rect{{fill:url(#a)}}</style>"),
                format!("<style>rect{{fill:url(#a)}}</style><pattern id='a'/><g class='{name}'/>"),
            ] {
                let _ = rewritten(format!("<svg>{start}{rects}</svg>").as_bytes());
            }
        });
        assert_linear("references", 1 << 20, Duration::from_secs(2), |size| {
            let references = "url(#a)".repeat(size / 7);
            let _ = rewritten(format!("<svg><g fill='{references}'/></svg>").as_bytes());
        });
        assert_linear("attributes", 1 << 18, Duration::from_secs(10), |size| {
            let attributes: String = (0..MAX_READ_ATTRIBUTES)
                .map(|at| format!(" a{at}='1'"))
                .collect();
            let element = format!("<g{attributes}/>");
            let elements = element.repeat(size / element.len());
            assert!(rewritten(format!("<svg>{elements}</svg>").as_bytes()).is_ok());
        });
    }

    const PIECES: &[&str] = &[
        "<g>",
        "</g>",
        "<rect ",
        "/>",
        ">",
        "fill=\"",
        "style=\"",
        "href=\"",
        "\"",
        "'",
        "url(",
        "#a",
        "host.example",
        ")",
        "(",
        ";",
        ":",
        "{",
        "}",
        "\\",
        "/*",
        "*/",
        "@import ",
        "<style>",
        "</style>",
        "&#10;",
        "&quot;",
        "&lt;",
        "&amp;",
        "<![CDATA[",
        "]]>",
        "<!--",
        "-->",
        " ",
        "red",
        "id=\"a\" ",
        "<use ",
        "<image ",
        "data:image/png;base64,",
        "x",
        ",",
        "é",
        "<text>",
        "</text>",
        "url(#a)",
        "\n",
        ".a",
        "http://",
        "[",
        "]",
        "[",
        "]",
        "*",
        "/",
        "@",
        "&#13;",
        "&#xA0;",
        "a'b\n",
        "x:\"",
        "x:'",
        "fill:url(#b)",
        "fill:url(host.example#b)",
    ];

    /// Long runs of the same few pieces, in every place of an image, take
    /// neither long nor much memory.
    #[test]
    fn repeated_pieces_take_linear_time() {
        const ROUNDS: u64 = 60;
        assert_linear("pieces", 1 << 16, Duration::from_secs(20), |size| {
            for round in 0..ROUNDS {
                let mut state = (round + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let mut run = || {
                    let mut unit = String::new();
                    for _ in 0..3 {
                        state ^= state << 13;
                        state ^= state >> 7;
                        state ^= state << 17;
                        unit += PIECES[(state % PIECES.len() as u64) as usize];
                    }
                    unit.repeat(size / unit.len())
                };
                let (first, second) = (run(), run());
                for source in [
                    format!("<svg><style>{first}{second}</style></svg>"),
                    format!("<svg><style>{first}{{fill:{second}}}</style></svg>"),
                    format!("<svg><rect style=\"{first}{second}\"/></svg>"),
                    format!("<svg><rect {first} {second}/></svg>"),
                    format!("<svg>{first}{second}</svg>"),
                ] {
                    let _ = rewritten(source.as_bytes());
                }
            }
        });
    }

    /// Whatever goes in, what comes out is an image that stays as it is and
    /// names nothing outside.
    #[test]
    fn random_images_stay_inside() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut below = |limit: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % limit as u64) as usize
        };
        let mut accepted = 0;
        for round in 0..20_000 {
            let mut middle = String::new();
            for _ in 0..below(12) {
                middle += PIECES[below(PIECES.len())];
            }
            let source = match round % 4 {
                0 => format!("<svg><rect fill=\"{middle}\"/></svg>"),
                1 => format!("<svg><rect style=\"{middle}\"/></svg>"),
                2 => format!("<svg><style>{middle}</style></svg>"),
                _ => format!("<svg>{middle}</svg>"),
            };
            let Ok(drawing) = rewritten(source.as_bytes()) else {
                continue;
            };
            accepted += 1;
            let markup = &drawing.markup;
            let again = rewritten(markup.as_bytes()).unwrap_or_else(|e| panic!("{markup}: {e}"));
            assert_eq!(&again.markup, markup, "{source:?}");
            assert_eq!(again.left_out, 0, "{source:?}: {markup:?}");
            check_styles(markup, &source);
        }
        assert!(accepted > 3_000, "{accepted}");
    }
}
