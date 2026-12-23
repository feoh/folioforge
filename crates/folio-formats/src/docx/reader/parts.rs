//! Side parts of a Word package: styles, numbering, relationships and notes.
use super::super::xml::Element;
use folio_core::model::{ListNumberDelimiter, ListNumberStyle};
use std::collections::HashMap;

/// `w:val` toggles are on when the element is present without a value.
pub(super) fn toggle(properties: &Element, name: &str) -> Option<bool> {
    let element = properties.child(name)?;
    match element.attr("w:val") {
        None | Some("true" | "1" | "on") => Some(true),
        Some("false" | "0" | "off") => Some(false),
        Some(_) => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum VerticalAlign {
    Baseline,
    Superscript,
    Subscript,
}

#[derive(Clone, Debug, Default)]
pub(super) struct RunStyle {
    pub(super) bold: Option<bool>,
    pub(super) bold_complex: Option<bool>,
    pub(super) italic: Option<bool>,
    pub(super) italic_complex: Option<bool>,
    pub(super) small_caps: Option<bool>,
    pub(super) strike: Option<bool>,
    pub(super) right_to_left: Option<bool>,
    pub(super) vertical: Option<VerticalAlign>,
    pub(super) underline: Option<bool>,
    pub(super) highlight: Option<bool>,
}

impl RunStyle {
    fn read(properties: &Element) -> Self {
        Self {
            bold: toggle(properties, "w:b"),
            bold_complex: toggle(properties, "w:bCs"),
            italic: toggle(properties, "w:i"),
            italic_complex: toggle(properties, "w:iCs"),
            small_caps: toggle(properties, "w:smallCaps"),
            strike: toggle(properties, "w:strike").or_else(|| toggle(properties, "w:dstrike")),
            right_to_left: toggle(properties, "w:rtl"),
            vertical: match properties.child_val("w:vertAlign") {
                Some("superscript") => Some(VerticalAlign::Superscript),
                Some("subscript") => Some(VerticalAlign::Subscript),
                Some(_) => Some(VerticalAlign::Baseline),
                None => None,
            },
            underline: properties.child_val("w:u").map(|value| value != "none"),
            highlight: properties
                .child_val("w:highlight")
                .map(|value| value != "none"),
        }
    }

    fn or(self, parent: &Self) -> Self {
        Self {
            bold: self.bold.or(parent.bold),
            bold_complex: self.bold_complex.or(parent.bold_complex),
            italic: self.italic.or(parent.italic),
            italic_complex: self.italic_complex.or(parent.italic_complex),
            small_caps: self.small_caps.or(parent.small_caps),
            strike: self.strike.or(parent.strike),
            right_to_left: self.right_to_left.or(parent.right_to_left),
            vertical: self.vertical.or(parent.vertical),
            underline: self.underline.or(parent.underline),
            highlight: self.highlight.or(parent.highlight),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Indentation {
    pub(super) left: Option<i64>,
    pub(super) hanging: Option<i64>,
}

impl Indentation {
    pub(super) fn read(properties: &Element) -> Self {
        let Some(element) = properties.child("w:ind") else {
            return Self::default();
        };
        let number = |names: [&str; 2]| {
            names
                .iter()
                .find_map(|name| element.attr(name))
                .and_then(|value| value.parse().ok())
        };
        Self {
            left: number(["w:left", "w:start"]),
            hanging: number(["w:hanging", "w:hanging"]),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct StyleEntry {
    name: String,
    based_on: Option<String>,
    run: Option<RunStyle>,
    numbering: Option<(Option<String>, Option<u32>)>,
    indentation: Indentation,
}

#[derive(Debug, Default)]
pub(super) struct Styles {
    paragraph: HashMap<String, StyleEntry>,
    character: HashMap<String, StyleEntry>,
}

/// Longest `basedOn` chain followed; also what stops a cycle.
const MAX_STYLE_ANCESTORS: usize = 64;

pub(super) fn read_numbering_reference(
    properties: &Element,
) -> Option<(Option<String>, Option<u32>)> {
    let numbering = properties.child("w:numPr")?;
    Some((
        numbering.child_val("w:numId").map(str::to_owned),
        numbering
            .child_val("w:ilvl")
            .and_then(|level| level.parse().ok()),
    ))
}

impl Styles {
    pub(super) fn read(root: &Element) -> Self {
        let mut styles = Self::default();
        for style in root.elements().filter(|child| child.name == "w:style") {
            let Some(id) = style.attr("w:styleId") else {
                continue;
            };
            let paragraph = style.child("w:pPr");
            let entry = StyleEntry {
                name: style.child_val("w:name").unwrap_or(id).to_owned(),
                based_on: style.child_val("w:basedOn").map(str::to_owned),
                run: style.child("w:rPr").map(RunStyle::read),
                numbering: paragraph.and_then(read_numbering_reference),
                indentation: paragraph.map(Indentation::read).unwrap_or_default(),
            };
            match style.attr("w:type") {
                Some("character") => styles.character.insert(id.to_owned(), entry),
                Some("paragraph") => styles.paragraph.insert(id.to_owned(), entry),
                _ => None,
            };
        }
        styles
    }

    fn ancestry<'a>(
        styles: &'a HashMap<String, StyleEntry>,
        id: &str,
    ) -> impl Iterator<Item = &'a StyleEntry> {
        std::iter::successors(styles.get(id), |entry| {
            entry
                .based_on
                .as_ref()
                .and_then(|parent| styles.get(parent))
        })
        .take(MAX_STYLE_ANCESTORS)
    }

    pub(super) fn paragraph_name(&self, id: &str) -> Option<&str> {
        self.paragraph.get(id).map(|entry| entry.name.as_str())
    }

    /// Names of a paragraph style and everything it is based on.
    pub(super) fn paragraph_names<'a>(&'a self, id: &str) -> impl Iterator<Item = &'a str> {
        Self::ancestry(&self.paragraph, id).map(|entry| entry.name.as_str())
    }

    pub(super) fn paragraph_numbering(&self, id: &str) -> Option<(String, u32)> {
        let mut number = None;
        let mut level = None;
        for entry in Self::ancestry(&self.paragraph, id) {
            if let Some((entry_number, entry_level)) = &entry.numbering {
                number = number.or_else(|| entry_number.clone());
                level = level.or(*entry_level);
            }
        }
        Some((number?, level.unwrap_or(0)))
    }

    pub(super) fn paragraph_indentation(&self, id: &str) -> Indentation {
        let mut result = Indentation::default();
        for entry in Self::ancestry(&self.paragraph, id) {
            result.left = result.left.or(entry.indentation.left);
            result.hanging = result.hanging.or(entry.indentation.hanging);
        }
        result
    }

    /// The names of a character style and of those it is based on.
    pub(super) fn character_names<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a str> {
        Self::ancestry(&self.character, id).map(|entry| entry.name.as_str())
    }

    pub(super) fn character_name(&self, id: &str) -> Option<&str> {
        self.character.get(id).map(|entry| entry.name.as_str())
    }

    /// Properties of a run: its own, then those of its style chain. A style
    /// without run properties ends the chain.
    pub(super) fn run_style(&self, properties: Option<&Element>, inherit: bool) -> RunStyle {
        let Some(properties) = properties else {
            return RunStyle::default();
        };
        let mut style = RunStyle::read(properties);
        if let Some(id) = properties.child_val("w:rStyle").filter(|_| inherit) {
            for entry in Self::ancestry(&self.character, id) {
                let Some(run) = &entry.run else { break };
                style = style.or(run);
            }
        }
        style
    }
}

#[derive(Clone, Debug)]
pub(super) struct Level {
    pub(super) format: String,
    pub(super) text: String,
    pub(super) start: i64,
    pub(super) indentation: Indentation,
}

impl Level {
    fn read(element: &Element) -> Self {
        Self {
            format: element.child_val("w:numFmt").unwrap_or_default().to_owned(),
            text: element
                .child_val("w:lvlText")
                .unwrap_or_default()
                .to_owned(),
            start: element
                .child_val("w:start")
                .and_then(|start| start.parse().ok())
                .unwrap_or(1),
            indentation: element
                .child("w:pPr")
                .map(Indentation::read)
                .unwrap_or_default(),
        }
    }

    /// `None` for a bullet.
    pub(super) fn marker(&self, level: u32) -> Option<(ListNumberStyle, ListNumberDelimiter)> {
        let style = match self.format.as_str() {
            "bullet" => return None,
            "decimal" => ListNumberStyle::Decimal,
            "lowerLetter" => ListNumberStyle::LowerAlpha,
            "upperLetter" => ListNumberStyle::UpperAlpha,
            "lowerRoman" => ListNumberStyle::LowerRoman,
            "upperRoman" => ListNumberStyle::UpperRoman,
            _ => ListNumberStyle::DefaultStyle,
        };
        let number = format!("%{}", level + 1);
        let delimiter = if self.text == format!("{number}.") {
            ListNumberDelimiter::Period
        } else if self.text == format!("{number})") {
            ListNumberDelimiter::OneParen
        } else if self.text == format!("({number})") {
            ListNumberDelimiter::TwoParens
        } else {
            ListNumberDelimiter::DefaultDelim
        };
        Some((style, delimiter))
    }
}

#[derive(Debug, Default)]
struct NumberingInstance {
    abstract_id: String,
    levels: HashMap<u32, Level>,
    starts: HashMap<u32, i64>,
}

#[derive(Debug, Default)]
pub(super) struct Numbering {
    abstracts: HashMap<String, HashMap<u32, Level>>,
    instances: HashMap<String, NumberingInstance>,
}

pub(super) struct ResolvedLevel<'a> {
    pub(super) abstract_id: &'a str,
    pub(super) level: &'a Level,
    /// A `startOverride` restarts the list at every item that uses it.
    pub(super) restart: Option<i64>,
}

fn level_index(element: &Element) -> Option<u32> {
    element.attr("w:ilvl")?.parse().ok()
}

impl Numbering {
    pub(super) fn read(root: &Element) -> Self {
        let mut numbering = Self::default();
        for element in root.elements() {
            match element.name.as_str() {
                "w:abstractNum" => {
                    let Some(id) = element.attr("w:abstractNumId") else {
                        continue;
                    };
                    let levels = element
                        .elements()
                        .filter(|child| child.name == "w:lvl")
                        .filter_map(|level| Some((level_index(level)?, Level::read(level))))
                        .collect();
                    numbering.abstracts.insert(id.to_owned(), levels);
                }
                "w:num" => {
                    let (Some(id), Some(abstract_id)) = (
                        element.attr("w:numId"),
                        element.child_val("w:abstractNumId"),
                    ) else {
                        continue;
                    };
                    let mut instance = NumberingInstance {
                        abstract_id: abstract_id.to_owned(),
                        ..NumberingInstance::default()
                    };
                    for change in element
                        .elements()
                        .filter(|child| child.name == "w:lvlOverride")
                    {
                        let Some(index) = level_index(change) else {
                            continue;
                        };
                        if let Some(level) = change.child("w:lvl") {
                            instance.levels.insert(index, Level::read(level));
                        }
                        if let Some(start) = change
                            .child_val("w:startOverride")
                            .and_then(|start| start.parse().ok())
                        {
                            instance.starts.insert(index, start);
                        }
                    }
                    numbering.instances.insert(id.to_owned(), instance);
                }
                _ => {}
            }
        }
        numbering
    }

    pub(super) fn level(&self, number: &str, level: u32) -> Option<ResolvedLevel<'_>> {
        let instance = self.instances.get(number)?;
        let base = self
            .abstracts
            .get(&instance.abstract_id)
            .and_then(|levels| levels.get(&level));
        Some(ResolvedLevel {
            abstract_id: &instance.abstract_id,
            level: instance.levels.get(&level).or(base)?,
            restart: instance.starts.get(&level).copied(),
        })
    }
}

#[derive(Clone, Debug)]
pub(super) struct Relationship {
    pub(super) kind: String,
    pub(super) target: String,
    pub(super) external: bool,
}

pub(super) fn read_relationships(root: &Element) -> HashMap<String, Relationship> {
    root.elements()
        .filter(|child| child.name.ends_with("Relationship"))
        .filter_map(|element| {
            Some((
                element.attr("Id")?.to_owned(),
                Relationship {
                    kind: element.attr("Type").unwrap_or_default().to_owned(),
                    target: element.attr("Target")?.to_owned(),
                    external: element.attr("TargetMode") == Some("External"),
                },
            ))
        })
        .collect()
}
