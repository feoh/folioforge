//! Graphic frames: tables, charts as tables of their data, and diagrams as
//! lists of their nodes.
use super::{
    SlideContext, Slides,
    tables::{cell, drawing_table, table},
    text::plain_words,
};
use crate::{
    docx::{reader::inlines::text, xml::Element},
    office_parts::Relationships,
};
use folio_core::model::{Attr, Block, Inline, Row};
use std::collections::{BTreeMap, HashMap};

const TABLE: &str = "http://schemas.openxmlformats.org/drawingml/2006/table";
const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const DIAGRAM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";

/// A paragraph that says what stood here, in one piece of text as in Pandoc.
fn placeholder_text(text: String) -> Block {
    Block::Para(vec![Inline::Str(text)])
}

fn attr(classes: &[&str], key: &str, value: &str) -> Attr {
    Attr {
        identifier: String::new(),
        classes: classes.iter().map(|class| (*class).to_owned()).collect(),
        key_values: vec![(key.to_owned(), value.to_owned())],
    }
}

fn named<'a>(parent: &'a Element, name: &'a str) -> impl Iterator<Item = &'a Element> {
    parent.elements().filter(move |child| child.name == name)
}

impl Slides<'_> {
    pub(super) fn graphic_frame(
        &mut self,
        frame: &Element,
        slide: &SlideContext,
        output: &mut Vec<Block>,
    ) -> Result<(), String> {
        let Some(data) = frame.path(&["a:graphic", "a:graphicData"]) else {
            return Ok(());
        };
        let Some(uri) = data.attr("uri") else {
            output.push(placeholder_text("[Graphic: no-uri]".into()));
            return Ok(());
        };
        match uri {
            TABLE => output.extend(data.child("a:tbl").and_then(drawing_table)),
            DIAGRAM => output.push(self.diagram(data, slide)),
            CHART => {
                let chart = match data
                    .child("c:chart")
                    .and_then(|chart| slide.relationships.by_id(chart.attr("r:id")?))
                {
                    Some(relationship) => self
                        .parts
                        .normalized_part(&relationship.target)
                        .ok()
                        .flatten(),
                    None => None,
                };
                let block = match chart {
                    Some(chart) => self.chart(&chart)?,
                    None => None,
                };
                output.push(
                    block.unwrap_or_else(|| placeholder_text(format!("[Graphic: other: {uri}]"))),
                );
            }
            _ => output.push(placeholder_text(format!("[Graphic: other: {uri}]"))),
        }
        Ok(())
    }

    /// The data of a chart, or `None` if it has no series with values.
    fn chart(&mut self, root: &Element) -> Result<Option<Block>, String> {
        let Some(chart) = root.child("c:chart") else {
            return Ok(None);
        };
        let plots: Vec<(&str, &Element)> = chart
            .child("c:plotArea")
            .into_iter()
            .flat_map(Element::elements)
            .filter_map(|plot| {
                let kind = plot.name.strip_prefix("c:")?.strip_suffix("Chart")?;
                Some((kind, plot))
            })
            .collect();
        let mut series = Vec::new();
        let all = plots.iter().flat_map(|(_, plot)| named(plot, "c:ser"));
        for (index, source) in all.enumerate() {
            if let Some(found) = self.series(source, index + 1)? {
                series.push(found);
            }
        }
        if series.is_empty() {
            return Ok(None);
        }
        let caption = chart
            .child("c:title")
            .map(chart_title)
            .filter(|title| !title.is_empty())
            .map(|title| vec![Block::Plain(title)])
            .unwrap_or_default();
        let mut kinds: Vec<&str> = Vec::new();
        for (kind, _) in &plots {
            if !kinds.contains(kind) {
                kinds.push(kind);
            }
        }
        // Series share a table only if all of them have the same categories.
        let is_uniform = series
            .iter()
            .all(|other| other.categories == series[0].categories);
        let tables = series
            .chunks(if is_uniform { series.len() } else { 1 })
            .map(|group| series_table(group, caption.clone()))
            .collect();
        Ok(Some(Block::Div(
            attr(&["chart"], "type", &kinds.join(" ")),
            tables,
        )))
    }

    fn series(&mut self, source: &Element, number: usize) -> Result<Option<Series>, String> {
        let points = |names: [&str; 2]| {
            names
                .iter()
                .find_map(|name| source.child(name))
                .map(cached_points)
                .unwrap_or_default()
        };
        let labels = points(["c:cat", "c:xVal"]);
        let mut values = points(["c:val", "c:yVal"]);
        if values.is_empty() {
            return Ok(None);
        }
        let last = labels.keys().chain(values.keys()).max().copied();
        let count = last.map_or(0, |last| last.saturating_add(1));
        self.cells = self
            .cells
            .checked_sub(count)
            .ok_or("charts hold more points than the limit allows")?;
        let name = match source.child("c:tx") {
            Some(name) => {
                let cached = cached_points(name);
                if cached.is_empty() {
                    name.child("c:v").map(Element::text).unwrap_or_default()
                } else {
                    cached.into_values().collect::<Vec<_>>().join(" ")
                }
            }
            None => format!("Series{number}"),
        };
        Ok(Some(Series {
            name,
            categories: (0..count)
                .map(|index| {
                    labels
                        .get(&index)
                        .cloned()
                        .unwrap_or_else(|| (index + 1).to_string())
                })
                .collect(),
            values: (0..count)
                .map(|index| values.remove(&index).unwrap_or_default())
                .collect(),
        }))
    }

    /// A SmartArt diagram: each node with children, followed by them.
    fn diagram(&mut self, data: &Element, slide: &SlideContext) -> Block {
        let Some(ids) = data.child("dgm:relIds") else {
            return placeholder_text("[Graphic: diagram-no-relIds]".into());
        };
        let (Some(model), Some(layout)) = (ids.attr("r:dm"), ids.attr("r:lo")) else {
            return placeholder_text("[Graphic: diagram-missing-rels]".into());
        };
        self.diagram_nodes(model, layout, &slide.relationships)
            .unwrap_or_else(|error| placeholder_text(format!("[Diagram parse error: {error}]")))
    }

    fn diagram_nodes(
        &mut self,
        model: &str,
        layout: &str,
        relationships: &Relationships,
    ) -> Result<Block, String> {
        let locate = |id: &str| {
            relationships
                .by_id(id)
                .map(|relationship| relationship.target.as_str())
                .ok_or_else(|| format!("Relationship not found: {id}"))
        };
        let (model, layout) = (locate(model)?, locate(layout)?);
        let mut load = |part: &str| {
            self.parts
                .normalized_part(part)?
                .ok_or_else(|| format!("File not found in archive: {part}"))
        };
        let (model, layout) = (load(model)?, load(layout)?);
        let points = model.child("dgm:ptLst").ok_or("Missing dgm:ptLst")?;
        let texts: HashMap<&str, Vec<Inline>> = named(points, "dgm:pt")
            .filter_map(|point| {
                let words = super::plain_text(point.child("dgm:t")?);
                (!words.is_empty()).then_some((point.attr("modelId")?, words))
            })
            .collect();
        let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        // A connection with a type links a node to its drawing, not to a child.
        for connection in model
            .child("dgm:cxnLst")
            .into_iter()
            .flat_map(|connections| named(connections, "dgm:cxn"))
            .filter(|connection| connection.attr("type").is_none())
        {
            if let (Some(parent), Some(child)) =
                (connection.attr("srcId"), connection.attr("destId"))
            {
                children.entry(parent).or_default().push(child);
            }
        }
        let mut blocks = Vec::new();
        for (parent, children) in children {
            let Some(title) = texts.get(parent) else {
                continue;
            };
            blocks.push(Block::Para(vec![Inline::Strong(title.clone())]));
            let items: Vec<_> = children
                .iter()
                .filter_map(|child| Some(vec![Block::Plain(texts.get(child)?.clone())]))
                .collect();
            if !items.is_empty() {
                blocks.push(Block::BulletList(items));
            }
        }
        let name = match layout.attr("uniqueId") {
            Some(id) => id.rsplit('/').next().unwrap_or_default(),
            None => "unknown",
        };
        Ok(Block::Div(
            attr(&["smartart", name], "layout", name),
            blocks,
        ))
    }
}

struct Series {
    name: String,
    categories: Vec<String>,
    values: Vec<String>,
}

/// Values that a chart keeps from its workbook, by index. Of a label with
/// several levels, only the innermost counts.
fn cached_points(source: &Element) -> BTreeMap<usize, String> {
    let level = source.descendant("c:lvl").or_else(|| {
        ["c:strRef", "c:numRef", "c:strLit", "c:numLit"]
            .iter()
            .find_map(|name| source.child(name))
    });
    let cache = level.map(|level| {
        level
            .child("c:strCache")
            .or_else(|| level.child("c:numCache"))
            .unwrap_or(level)
    });
    let mut points = BTreeMap::new();
    for point in cache.into_iter().flat_map(|cache| named(cache, "c:pt")) {
        if let Some(index) = point.attr("idx").and_then(|index| index.parse().ok())
            && let Some(value) = point.child("c:v")
        {
            points.insert(index, value.text());
        }
    }
    points
}

fn chart_title(title: &Element) -> Vec<Inline> {
    let Some(source) = title.child("c:tx") else {
        return Vec::new();
    };
    match source.child("c:rich") {
        Some(rich) => super::plain_text(rich),
        None => plain_words(
            &cached_points(source)
                .into_values()
                .collect::<Vec<_>>()
                .join(" "),
        ),
    }
}

fn series_table(series: &[Series], caption: Vec<Block>) -> Block {
    let row = |cells: Vec<Vec<Inline>>| Row {
        attr: Attr::empty(),
        cells: cells
            .into_iter()
            .map(|content| cell(content, 1, 1))
            .collect(),
    };
    let head = std::iter::once(Vec::new())
        .chain(series.iter().map(|series| text(&series.name)))
        .collect();
    let body = series[0]
        .categories
        .iter()
        .enumerate()
        .map(|(index, category)| {
            row(std::iter::once(text(category))
                .chain(series.iter().map(|series| text(&series.values[index])))
                .collect())
        })
        .collect();
    table(series.len() + 1, row(head), body, caption)
}
