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
use folio_core::model::ValidationLimits;
use std::collections::HashMap;
use std::rc::Rc;

const NAMESPACE: &str = "http://www.w3.org/2000/svg";
const LIMITS: ValidationLimits = ValidationLimits {
    max_depth: 128,
    max_nodes: 200_000,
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

/// An SVG image that is safe to draw.
#[derive(Debug)]
pub(super) struct Drawing {
    pub(super) markup: String,
    /// How many references and other parts it lost that could be visible.
    pub(super) left_out: usize,
    /// How many fonts it lost, which only programs that show HTML would use.
    pub(super) left_out_fonts: usize,
}

/// Write the image anew, or say what in it is not supported.
pub(super) fn rewritten(bytes: &[u8]) -> Result<Drawing, String> {
    if bytes.starts_with(b"\x1f\x8b") {
        return Err("it is compressed; use an SVG image that is not".to_owned());
    }
    let source = std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_owned())?;
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let content = xml_tree::parse(source, LIMITS)?;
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
    check_canvas(root)?;
    let mut writer = Writer {
        namespace: &root.namespace,
        output: String::with_capacity(source.len()),
        left_out: 0,
        left_out_fonts: 0,
        pixels: 0,
        parts: HashMap::new(),
        classes: HashMap::new(),
        any_class: Uses::new(),
        nodes: Vec::new(),
        followed: 0,
    };
    writer.element(root, true)?;
    writer.check_repetition()?;
    Ok(Drawing {
        markup: writer.output,
        left_out: writer.left_out,
        left_out_fonts: writer.left_out_fonts,
    })
}

/// Refuse a canvas that takes much memory, however small the image is.
fn check_canvas(root: &Element) -> Result<(), String> {
    let plain = |name: &str| {
        let value = root.attributes.iter().find(|(key, _)| key == name)?;
        let value = value.1.trim();
        let digits = value.trim_end_matches(|ch: char| ch.is_ascii_alphabetic());
        let unit = value[digits.len()..].to_ascii_lowercase();
        let pixels = match unit.as_str() {
            "" | "px" => 1.0,
            "in" => 96.0,
            "cm" => 96.0 / 2.54,
            "mm" => 96.0 / 25.4,
            "pt" => 96.0 / 72.0,
            "pc" | "em" | "rem" => 16.0,
            "ex" | "ch" => 8.0,
            _ => return None,
        };
        Some(digits.trim().parse::<f64>().ok()? * pixels)
    };
    let view_box: Vec<f64> = root
        .attributes
        .iter()
        .find(|(key, _)| key == "viewBox")
        .map(|(_, value)| {
            value
                .split(|ch: char| ch == ',' || ch.is_whitespace())
                .filter(|number| !number.is_empty())
                .map(|number| number.parse().unwrap_or(f64::NAN))
                .collect()
        })
        .unwrap_or_default();
    let side = |name, index: usize| {
        plain(name)
            .or_else(|| view_box.get(index).copied())
            .unwrap_or(1024.0)
    };
    // This is false also for something that is no number.
    if side("width", 2) * side("height", 3) <= MAX_CANVAS {
        Ok(())
    } else {
        Err(format!(
            "its canvas has more than {MAX_CANVAS} pixels, or no size"
        ))
    }
}

/// An element that was written, for `Writer::check_repetition`.
#[derive(Default)]
struct Node {
    children: Vec<usize>,
    /// The parts that it draws, and how often.
    uses: Uses,
    classes: Vec<String>,
    /// Most points of the line that it draws.
    points: u64,
    /// What it draws, once that is known.
    drawn: Option<Drawn>,
    is_being_counted: bool,
}

#[derive(Clone, Copy, Default)]
struct Drawn {
    elements: u64,
    points: u64,
}

/// How often an element draws a part that it refers to.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Times {
    Once,
    /// Its content inherits the reference.
    EachElement,
    EachPoint,
}

impl Times {
    fn of(property: &str) -> Self {
        match property.to_ascii_lowercase().as_str() {
            "fill" | "stroke" | "marker-start" | "marker-end" => Self::EachElement,
            "marker" | "marker-mid" => Self::EachPoint,
            // A variable can stand for the value of any property.
            name if name.starts_with("--") => Self::EachPoint,
            _ => Self::Once,
        }
    }
}

/// References to parts of the image.
type Uses = HashMap<Rc<str>, Times>;

fn note_use(uses: &mut Uses, id: Rc<str>, times: Times) {
    let noted = uses.entry(id).or_insert(times);
    *noted = times.max(*noted);
}

struct Writer<'a> {
    /// The namespace of the elements to write.
    namespace: &'a str,
    output: String,
    left_out: usize,
    left_out_fonts: usize,
    /// Pixels of all images inside.
    pixels: u64,
    /// Which element has an identifier.
    parts: HashMap<Rc<str>, usize>,
    /// What the rules of stylesheets refer to, by the classes they are for.
    classes: HashMap<String, Uses>,
    any_class: Uses,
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
    fn element(&mut self, element: &Element, is_root: bool) -> Result<Option<usize>, String> {
        if *element.namespace != *self.namespace {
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
        self.nodes.push(Node::default());
        let mut uses = Uses::new();
        self.output.push('<');
        self.output.push_str(name);
        if is_root {
            self.push_attribute("xmlns", NAMESPACE);
            self.push_attribute("xmlns:xlink", xml_tree::XLINK);
        }
        if let Some(address) = link {
            if let Some(id) = address.strip_prefix('#') {
                uses.insert(id.into(), Times::Once);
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
                    Content::Text(text) => self.push_escaped(text),
                    Content::Element(child) => {
                        if let Some(child) = self.element(child, false)? {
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
                // No element has this many, so that the search stays short.
                || written.len() >= 128
                || written.contains(&name)
            {
                continue;
            }
            written.push(name);
            match name {
                "id" => {
                    self.parts.entry(value.as_str().into()).or_insert(index);
                    self.push_attribute(name, value);
                }
                "class" => {
                    self.push_attribute(name, value);
                }
                "style" => {
                    let declarations = self.declarations(value, uses, is_root);
                    self.push_attribute(name, &declarations);
                }
                _ => match references(value) {
                    Some(ids) => {
                        for id in ids {
                            note_use(uses, id.into(), Times::of(name));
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
        // Rules may come after what they are for, so note the classes only.
        self.nodes[index].classes = element
            .attributes
            .iter()
            .find(|(name, _)| name == "class")
            .map_or("", |(_, value)| value)
            .split_whitespace()
            .map(str::to_owned)
            .collect();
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
            if is_root && is_size(property) {
                self.left_out += 1;
                continue;
            }
            match references(value).filter(|_| is_name) {
                Some(ids) => {
                    let times = Times::of(property);
                    for id in ids {
                        note_use(uses, id.into(), times);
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
                let is_harmless = ["@charset", "@font-face", "@keyframes", "@namespace"]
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
                        || ch.is_whitespace()
                        || "-_.#*,>+~:=[]\"'()^$|".contains(ch)
                });
            if !is_selector || body.contains(['{', '}']) {
                self.left_out += 1;
                continue;
            }
            let mut uses = Uses::new();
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
            // The class counts only if it is on the element itself, and a
            // condition can turn it into its opposite.
            let class = part
                .trim()
                .split_once('.')
                .filter(|_| {
                    !part
                        .trim()
                        .contains(|ch: char| ch.is_whitespace() || ">+~:[|".contains(ch))
                })
                .map(|(_, rest)| {
                    rest.split(|ch: char| !ch.is_alphanumeric() && ch != '-' && ch != '_')
                        .next()
                        .unwrap_or_default()
                        .to_owned()
                });
            let noted = match class {
                Some(class) => self.classes.entry(class).or_default(),
                None => &mut self.any_class,
            };
            for (id, times) in uses {
                note_use(noted, Rc::clone(id), *times);
            }
        }
        Ok(())
    }

    /// Refuse an image whose parts repeat each other so often that drawing it
    /// takes very long or much memory.
    fn check_repetition(&mut self) -> Result<(), String> {
        self.count_drawn(0, 0).map(|_| ())
    }

    fn count_drawn(&mut self, index: usize, reference_depth: usize) -> Result<Drawn, String> {
        if let Some(drawn) = self.nodes[index].drawn {
            return Ok(drawn);
        }
        // Programs that draw do not follow a circle.
        if self.nodes[index].is_being_counted {
            return Ok(Drawn::default());
        }
        if reference_depth > MAX_REFERENCE_DEPTH {
            return Err("its parts refer to each other too deeply".to_owned());
        }
        self.nodes[index].is_being_counted = true;
        let mut drawn = Drawn {
            elements: 1,
            points: self.nodes[index].points,
        };
        for child in std::mem::take(&mut self.nodes[index].children) {
            let child = self.count_drawn(child, reference_depth)?;
            drawn.elements = drawn.elements.saturating_add(child.elements);
            drawn.points = drawn.points.saturating_add(child.points);
        }
        let mut targets = std::mem::take(&mut self.nodes[index].uses);
        self.follow(self.any_class.len())?;
        for (id, times) in &self.any_class {
            note_use(&mut targets, Rc::clone(id), *times);
        }
        for class in std::mem::take(&mut self.nodes[index].classes) {
            self.follow(1 + self.classes.get(&class).map_or(0, HashMap::len))?;
            for (id, times) in self.classes.get(&class).into_iter().flatten() {
                note_use(&mut targets, Rc::clone(id), *times);
            }
        }
        self.follow(targets.len())?;
        let mut parts = Vec::with_capacity(targets.len());
        for (id, times) in targets {
            if let Some(&part) = self.parts.get(&id) {
                parts.push((times, self.count_drawn(part, reference_depth + 1)?));
            }
        }
        // First what the element draws itself, because that inherits the rest.
        parts.sort_unstable_by_key(|(times, _)| *times);
        let mut own = drawn;
        for (times, part) in parts {
            let times = match times {
                Times::Once => 1,
                Times::EachElement => own.elements,
                Times::EachPoint => own.elements.max(own.points),
            };
            drawn.elements = drawn
                .elements
                .saturating_add(part.elements.saturating_mul(times));
            drawn.points = drawn
                .points
                .saturating_add(part.points.saturating_mul(times));
            if times == 1 {
                own = drawn;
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

/// Whether a rule may be for the first element, whose size is the canvas.
fn may_select_root(selector: &str) -> bool {
    // It has no parent, so that a name of another element rules it out.
    selector.split(',').any(|part| {
        let last = part
            .trim()
            .rsplit(|ch: char| ch.is_whitespace() || ">+~".contains(ch))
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

/// Whether this can name a part of the image.
fn is_reference(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|ch| ch.is_alphanumeric() || "-_.:".contains(ch))
}

/// The parts of the image that a value refers to, or nothing if it could refer
/// to anything else. Only a function can, and a backslash can disguise one.
fn references(value: &str) -> Option<Vec<&str>> {
    if value.contains(['\\', '@', '{', '}', '<']) || value.contains("/*") || !is_closed(value) {
        return None;
    }
    let mut ids = Vec::new();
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
    Some(ids)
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
                .contains("compressed")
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
            ("<g fill='url(#", ")'/>"),
            ("<g style='mask:url(#", ")'/>"),
        ] {
            assert!(
                rewritten(nested(open, close, 3).as_bytes()).is_ok(),
                "{open}"
            );
            assert!(problem(&nested(open, close, 9)).contains("too often"));
            assert!(problem(&nested(open, close, 5000)).contains("too"));
        }
        // The same through classes, also when the rules come last.
        let mut source = "<svg><g id='p0'/>".to_owned();
        let mut rules = String::new();
        for level in 1..9 {
            source += &format!("<g id='p{level}'>");
            source += &format!("<g class='x c{level}'/>").repeat(10);
            source += "</g>";
            rules += &format!("rect, g.c{level}{{clip-path:url(#p{})}}", level - 1);
        }
        assert!(problem(&format!("{source}<style>{rules}</style></svg>")).contains("too often"));
        // The class that counts need not be the first of a selector.
        let nested_rules = rules.replace("rect, g.c", ".r .c");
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
            "<g style='--m:url(#m);marker-mid:var(--m)'>",
        ] {
            let source = format!("<svg>{marker}{group}{line}</g></svg>");
            assert!(problem(&source).contains("too often"), "{group}");
        }
        let children = "<rect/>".repeat(40_000);
        let source = format!("<svg>{marker}<g fill='url(#m)'>{children}</g></svg>");
        assert!(problem(&source).contains("too often"));
        let points = "1 ".repeat(100_000);
        let marker = format!(
            "<svg><marker id='m'><g/><g/><g/><g/></marker><path marker-mid='url(#m)' d='{points}'/></svg>"
        );
        assert!(problem(&marker).contains("too often"));
        // A circle is not followed.
        for source in [
            "<svg><g id='a'><use href='#a'/></g></svg>",
            "<svg><g id='a'><use href='#b'/></g><g id='b'><use href='#a'/></g></svg>",
            "<svg><style>*{mask:url(#a)}</style><mask id='a'><g/></mask></svg>",
        ] {
            assert!(rewritten(source.as_bytes()).is_ok(), "{source}");
        }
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
        assert_linear("attributes", 1 << 18, Duration::from_secs(10), |size| {
            let attributes: String = (0..size / 12).map(|at| format!(" a{at}='1'")).collect();
            let _ = rewritten(format!("<svg><g{attributes}/></svg>").as_bytes());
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
