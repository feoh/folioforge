//! Text bodies: runs, links, and paragraphs that lists are made of.
use super::{SlideContext, is_blank, placeholder, placeholder_type};
use crate::{
    docx::{
        math::omml_to_tex,
        reader::inlines::{Wrapper, extend, space_out, text},
        xml::Element,
    },
    office_parts::Relationships,
};
use folio_core::model::{
    Attr, Block, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType, Target,
};

/// Deepest list level that still nests, so that a file cannot ask for
/// arbitrarily deep lists. PowerPoint itself has nine levels.
const MAX_LEVEL: i64 = 64;

#[derive(Clone, Copy, Debug)]
enum Marker {
    Bullet,
    Number(ListAttributes),
}

/// Placeholder types that inherit from each other, by the type to look for.
fn compatible_types(kind: &str, in_master: bool) -> &[&str] {
    match kind {
        "body" => &["body", "obj"],
        "obj" if in_master => &["obj", "body"],
        "obj" => &["obj"],
        _ => &[],
    }
}

/// Where the paragraphs of a shape look for their markers, nearest first.
pub(super) struct ListStyles<'a>(Vec<&'a Element>);

impl<'a> ListStyles<'a> {
    pub(super) fn new(body: &'a Element, own: Option<&Element>, slide: &'a SlideContext) -> Self {
        let mut styles: Vec<&Element> = body.child("a:lstStyle").into_iter().collect();
        let kind = own.map(placeholder_type);
        if let Some(own) = own {
            let index = own.attr("idx");
            let layout = slide.layout.as_deref();
            let inherited = layout
                .filter(|_| index.is_some())
                .and_then(|layout| inherited_shape(layout, |other| other.attr("idx") == index))
                .or_else(|| shape_by_type(layout?, placeholder_type(own), false));
            let master = slide
                .master
                .as_deref()
                .and_then(|master| shape_by_type(master, placeholder_type(own), true));
            styles.extend(
                [inherited, master]
                    .into_iter()
                    .flatten()
                    .filter_map(|shape| shape.path(&["p:txBody", "a:lstStyle"])),
            );
        }
        let category = match kind {
            Some("obj" | "body" | "subTitle") => "p:bodyStyle",
            _ => "p:otherStyle",
        };
        styles.extend(
            slide
                .master
                .as_deref()
                .and_then(|master| master.path(&["p:txStyles", category])),
        );
        Self(styles)
    }

    fn marker(&self, properties: Option<&Element>, level: i64) -> Option<Marker> {
        let own = properties.and_then(marker_choice);
        let name = format!("a:lvl{}pPr", level + 1);
        own.or_else(|| {
            self.0
                .iter()
                .find_map(|style| style.child(&name).and_then(marker_choice))
        })
        .flatten()
    }
}

fn inherited_shape(template: &Element, matches: impl Fn(&Element) -> bool) -> Option<&Element> {
    template
        .path(&["p:cSld", "p:spTree"])?
        .elements()
        .find(|shape| shape.name == "p:sp" && placeholder(shape).is_some_and(&matches))
}

fn shape_by_type<'a>(template: &'a Element, kind: &str, in_master: bool) -> Option<&'a Element> {
    let types = match compatible_types(kind, in_master) {
        [] => std::slice::from_ref(&kind),
        types => types,
    };
    types
        .iter()
        .find_map(|kind| inherited_shape(template, |other| placeholder_type(other) == *kind))
}

/// The marker that paragraph properties set, `Some(None)` if they remove it.
fn marker_choice(properties: &Element) -> Option<Option<Marker>> {
    properties
        .elements()
        .find_map(|child| match child.name.as_str() {
            "a:buNone" => Some(None),
            "a:buChar" | "a:buBlip" => Some(Some(Marker::Bullet)),
            "a:buAutoNum" => Some(Some(Marker::Number(numbering(child)))),
            _ => None,
        })
}

fn numbering(marker: &Element) -> ListAttributes {
    let kind = marker.attr("type").unwrap_or("arabicPeriod");
    let style = [
        ("alphaLc", ListNumberStyle::LowerAlpha),
        ("alphaUc", ListNumberStyle::UpperAlpha),
        ("romanLc", ListNumberStyle::LowerRoman),
        ("romanUc", ListNumberStyle::UpperRoman),
        ("arabic", ListNumberStyle::Decimal),
    ]
    .into_iter()
    .find_map(|(prefix, style)| kind.starts_with(prefix).then_some(style))
    .unwrap_or(ListNumberStyle::DefaultStyle);
    let delimiter = if kind.ends_with("ParenBoth") {
        ListNumberDelimiter::TwoParens
    } else if kind.ends_with("ParenR") {
        ListNumberDelimiter::OneParen
    } else if kind.ends_with("Period") {
        ListNumberDelimiter::Period
    } else {
        ListNumberDelimiter::DefaultDelim
    };
    ListAttributes {
        start: marker
            .attr("startAt")
            .and_then(|start| start.parse().ok())
            .unwrap_or(1),
        style,
        delimiter,
    }
}

struct Paragraph {
    level: i64,
    marker: Option<Marker>,
    content: Vec<Inline>,
}

pub(super) fn body_blocks(
    body: &Element,
    styles: &ListStyles<'_>,
    relationships: &Relationships,
) -> Vec<Block> {
    let mut paragraphs: Vec<Paragraph> = paragraphs(body)
        .map(|paragraph| {
            let properties = paragraph.child("a:pPr");
            let level = properties
                .and_then(|properties| properties.attr("lvl")?.parse::<i64>().ok())
                .unwrap_or(0)
                .clamp(-1, MAX_LEVEL);
            Paragraph {
                level,
                marker: styles.marker(properties, level),
                content: paragraph_inlines(paragraph, relationships),
            }
        })
        .collect();
    let mut blocks = Vec::new();
    list_blocks(&mut paragraphs, &mut blocks);
    blocks
}

/// Turn paragraphs into blocks. A list item owns what follows it at a deeper
/// level.
fn list_blocks(paragraphs: &mut [Paragraph], output: &mut Vec<Block>) {
    let mut start = 0;
    while let Some(first) = paragraphs.get_mut(start) {
        let level = first.level;
        let Some(marker) = first.marker else {
            output.push(Block::Para(std::mem::take(&mut first.content)));
            start += 1;
            continue;
        };
        if is_blank(&first.content) {
            start += 1;
            continue;
        }
        let mut items = Vec::new();
        while let Some(item) = paragraphs.get(start) {
            // An empty item leaves no trace, but keeps its children from the
            // item before it.
            let is_childless = paragraphs
                .get(start + 1)
                .is_none_or(|next| next.level <= level);
            if item.level == level
                && item.marker.is_some()
                && is_blank(&item.content)
                && is_childless
            {
                start += 1;
                continue;
            }
            let continues = item.level == level
                && !is_blank(&item.content)
                && item.marker.as_ref().is_some_and(|other| {
                    std::mem::discriminant(other) == std::mem::discriminant(&marker)
                });
            if !continues {
                break;
            }
            let children = paragraphs[start + 1..]
                .iter()
                .take_while(|paragraph| paragraph.level > level)
                .count();
            let content = std::mem::take(&mut paragraphs[start].content);
            let mut blocks = vec![Block::Plain(content)];
            start += 1;
            list_blocks(&mut paragraphs[start..start + children], &mut blocks);
            blocks.shrink_to_fit();
            items.push(blocks);
            start += children;
        }
        output.push(match marker {
            Marker::Bullet => Block::BulletList(items),
            Marker::Number(attributes) => Block::OrderedList(attributes, items),
        });
    }
}

fn paragraphs(body: &Element) -> impl Iterator<Item = &Element> {
    body.elements().filter(|child| child.name == "a:p")
}

/// Text of a body as words, without formatting, breaks and formulas.
pub(super) fn plain_text(body: &Element) -> Vec<Inline> {
    let mut text = String::new();
    for paragraph in paragraphs(body) {
        for child in paragraph.elements() {
            match child.name.as_str() {
                "a:r" | "a:fld" => {
                    if let Some(run) = child.child("a:t") {
                        text.push_str(&run.text());
                    }
                }
                "a:br" => text.push(' '),
                _ => {}
            }
        }
        text.push(' ');
    }
    plain_words(&text)
}

pub(super) fn plain_words(text: &str) -> Vec<Inline> {
    let mut inlines = Vec::new();
    for word in text
        .split([' ', '\t', '\n', '\r'])
        .filter(|word| !word.is_empty())
    {
        if !inlines.is_empty() {
            inlines.push(Inline::Space);
        }
        inlines.push(Inline::Str(word.to_owned()));
    }
    inlines.shrink_to_fit();
    inlines
}

/// The link of a run, by relationship. A run with an action, such as a jump
/// to another slide, has none.
fn link_id(run: &Element) -> Option<&str> {
    let link = run.path(&["a:rPr", "a:hlinkClick"])?;
    if link.attr("action").is_some() {
        return None;
    }
    link.attr("r:id")
}

fn paragraph_inlines(paragraph: &Element, relationships: &Relationships) -> Vec<Inline> {
    let mut output = Vec::new();
    // Runs in a row with one format are one piece of text, and so are runs in
    // a row with one link.
    let mut piece: Vec<Inline> = Vec::new();
    let mut piece_format = Vec::new();
    let mut group = Vec::new();
    let mut group_link = None;
    let mut finish = |link: Option<&str>, mut group: Vec<Inline>| {
        if let Some(link) = link {
            let wrapper = match relationships.by_id(link) {
                Some(relationship) => Wrapper::Link(
                    Attr::empty(),
                    Target {
                        url: relationship.address.clone(),
                        title: String::new(),
                    },
                ),
                None => Wrapper::Span(Attr::empty()),
            };
            group = vec![wrapper.wrap(group)];
        }
        extend(&mut output, group);
    };
    for child in paragraph.elements() {
        let (format, content) = match child.name.as_str() {
            "a:r" | "a:fld" => (run_format(child), run_text(child)),
            "a:br" => (Vec::new(), vec![Inline::LineBreak]),
            "a14:m" => (Vec::new(), math(child)),
            _ => continue,
        };
        let link = link_id(child);
        if format != piece_format || link != group_link {
            let format = std::mem::replace(&mut piece_format, format);
            extend(&mut group, space_out(format, std::mem::take(&mut piece)));
        }
        if link != group_link {
            finish(group_link, std::mem::take(&mut group));
            group_link = link;
        }
        extend(&mut piece, content);
    }
    extend(&mut group, space_out(piece_format, piece));
    finish(group_link, group);
    output.shrink_to_fit();
    output
}

/// Formatting that the document model can express, outermost first.
fn run_format(run: &Element) -> Vec<Wrapper> {
    let properties = run.child("a:rPr");
    let property = |name: &str| properties.and_then(|properties| properties.attr(name));
    let is_set = |name: &str| matches!(property(name), Some("1" | "true"));
    let baseline = property("baseline")
        .and_then(|baseline| baseline.parse::<i64>().ok())
        .unwrap_or(0);
    let mut wrappers = Vec::new();
    if is_set("b") {
        wrappers.push(Wrapper::Strong);
    }
    if is_set("i") {
        wrappers.push(Wrapper::Emph);
    }
    match baseline {
        1.. => wrappers.push(Wrapper::Superscript),
        ..0 => wrappers.push(Wrapper::Subscript),
        0 => {}
    }
    wrappers
}

fn run_text(run: &Element) -> Vec<Inline> {
    let mut content = String::new();
    for part in run.elements().filter(|child| child.name == "a:t") {
        content.push_str(&part.text());
    }
    text(&content)
}

fn math(element: &Element) -> Vec<Inline> {
    element
        .elements()
        .filter_map(|child| match child.name.as_str() {
            "m:oMath" => Some(Inline::Math(MathType::InlineMath, omml_to_tex(&[child]))),
            "m:oMathPara" => {
                let formulas: Vec<_> = child
                    .elements()
                    .filter(|formula| formula.name == "m:oMath")
                    .map(|formula| omml_to_tex(&[formula]))
                    .collect();
                let tex = match formulas.as_slice() {
                    [formula] => formula.clone(),
                    formulas => formulas.iter().map(|tex| format!("{{{tex}}}")).collect(),
                };
                Some(Inline::Math(MathType::DisplayMath, tex))
            }
            _ => None,
        })
        .collect()
}
