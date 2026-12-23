//! Comparison of Office output made without a shared reference document.
//!
//! Pandoc's reference documents may not be shipped, so the look of each tool's
//! output is its own. This comparison leaves out only the parts and elements
//! that hold the look. Members, content, structure and relationships have to be
//! equal, and Folioforge has to define every style name that Pandoc defines.
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Parts that say how text looks, by format.
const DOCX_LOOK: [&str; 5] = [
    "docProps/app.xml",
    "word/fontTable.xml",
    "word/styles.xml",
    "word/theme/theme1.xml",
    "word/webSettings.xml",
];
const PPTX_LOOK: [&str; 3] = ["docProps/app.xml", "ppt/presProps.xml", "ppt/viewProps.xml"];
const PPTX_LOOK_DIRECTORIES: [&str; 4] = [
    "ppt/theme/",
    "ppt/slideLayouts/",
    "ppt/slideMasters/",
    "ppt/notesMasters/",
];

type StyleNames = BTreeSet<Vec<String>>;

/// What stays of one tool's output.
struct Substance {
    content: Value,
    styles: StyleNames,
}

/// The first difference between two normalized outputs other than their look.
pub(crate) fn difference(
    kind: &str,
    reference: Value,
    candidate: Value,
    compare: impl Fn(&Value, &Value) -> Option<String>,
) -> Result<Option<String>, String> {
    let reference = substance(kind, reference)?;
    let candidate = substance(kind, candidate)?;
    if let Some(difference) = compare(&reference.content, &candidate.content) {
        return Ok(Some(difference));
    }
    if reference.styles.is_empty() {
        return Err("the reference output defines no styles or layouts".into());
    }
    let missing: Vec<_> = reference.styles.difference(&candidate.styles).collect();
    Ok((!missing.is_empty()).then(|| format!("style names missing in Folioforge: {missing:?}")))
}

fn substance(kind: &str, mut output: Value) -> Result<Substance, String> {
    if kind == "xml" {
        let events = take_events(&mut output)?;
        let styles = opendocument_styles(&events);
        let content = without_opendocument_look(events);
        return Ok(Substance {
            content: Value::Array(content),
            styles,
        });
    }
    let members = output
        .as_object_mut()
        .ok_or("a package comparison requires members")?;
    let mut styles = StyleNames::new();
    let names: Vec<String> = members.keys().cloned().collect();
    for name in names {
        let Some(part) = members.get_mut(&name) else {
            continue;
        };
        if name == "styles.xml" {
            styles = opendocument_styles(&take_events(part)?);
        } else if name == "word/styles.xml" {
            styles = word_styles(&take_events(part)?);
        } else if name.starts_with("ppt/slideLayouts/") && name.ends_with(".xml") {
            styles.extend(used_layout_name(&name, &take_events(part)?));
        } else if name == "ppt/presentation.xml" {
            // The default text style, and settings of the application.
            let mut events = take_events(part)?;
            for element in ["p:defaultTextStyle", "p:extLst"] {
                events = without_element(events, element);
            }
            *part = Value::Array(events);
        } else if name == "word/document.xml" {
            let events = take_events(part)?;
            *part = Value::Array(without_blanks_in_section(events));
        } else if ["ppt/notesSlides/", "ppt/slides/"]
            .iter()
            .any(|directory| name.starts_with(directory))
            && name.ends_with(".xml")
        {
            for event in part.as_array_mut().into_iter().flatten() {
                let element = event[1].clone();
                if event[0] == "start"
                    && let Some(attributes) = event[2].as_array_mut()
                {
                    attributes.retain(|pair| !comes_from_layout(&element, &pair[0]));
                }
            }
        } else if name.ends_with(".rels") {
            // The order in which relationships are listed has no meaning.
            let mut events = take_events(part)?;
            events.sort_by_key(Value::to_string);
            *part = Value::Array(events);
        } else if DOCX_LOOK.contains(&name.as_str())
            || PPTX_LOOK.contains(&name.as_str())
            || PPTX_LOOK_DIRECTORIES
                .iter()
                .any(|directory| name.starts_with(directory))
        {
            *part = Value::Null;
        }
    }
    Ok(Substance {
        content: output,
        styles,
    })
}

/// Whether a slide takes an attribute from its layout or master: the places of
/// pictures, and the field for the number of a notes page.
fn comes_from_layout(element: &Value, attribute: &Value) -> bool {
    match element.as_str() {
        Some("a:off" | "a:ext") => true,
        Some("a:fld") => attribute == "id",
        _ => false,
    }
}

/// Take the events of an XML part, leaving nothing.
fn take_events(part: &mut Value) -> Result<Vec<Value>, String> {
    match part.take() {
        Value::Array(events) => Ok(events),
        _ => Err("expected an XML part".into()),
    }
}

/// Index and name of each start tag.
fn starts(events: &[Value]) -> impl Iterator<Item = (usize, &str)> {
    events
        .iter()
        .enumerate()
        .filter(|(_, event)| event[0] == "start")
        .map(|(index, event)| (index, event[1].as_str().unwrap_or_default()))
}

fn attribute(event: &Value, name: &str) -> Option<String> {
    event[2]
        .as_array()?
        .iter()
        .find_map(|pair| (pair[0] == name).then(|| pair[1].as_str().unwrap_or_default().to_owned()))
}

/// Kind, identifier and name of each Word style.
fn word_styles(events: &[Value]) -> StyleNames {
    let mut styles = StyleNames::new();
    let mut open = None;
    for (index, name) in starts(events) {
        let event = &events[index];
        if name == "w:style" {
            open = attribute(event, "w:type").zip(attribute(event, "w:styleId"));
        } else if name == "w:name"
            && let Some((kind, id)) = open.take()
        {
            styles.insert(vec![
                kind,
                id,
                attribute(event, "w:val").unwrap_or_default(),
            ]);
        }
    }
    styles
}

/// Element, family and name of each named OpenDocument style.
fn opendocument_styles(events: &[Value]) -> StyleNames {
    let mut styles = StyleNames::new();
    let mut is_named = false;
    for event in events {
        let name = event[1].as_str().unwrap_or_default();
        if name == "office:styles" {
            is_named = event[0] == "start";
        } else if is_named
            && event[0] == "start"
            && let Some(style) = attribute(event, "style:name")
        {
            let family = attribute(event, "style:family").unwrap_or_default();
            styles.insert(vec![name.to_owned(), family, style]);
        }
    }
    styles
}

/// The layouts that the writer chooses from keep their names and files.
fn used_layout_name(part: &str, events: &[Value]) -> Option<Vec<String>> {
    const USED: [&str; 7] = [
        "Title Slide",
        "Title and Content",
        "Section Header",
        "Two Content",
        "Comparison",
        "Content with Caption",
        "Blank",
    ];
    let (index, _) = starts(events).find(|(_, name)| *name == "p:cSld")?;
    let name = attribute(&events[index], "name")?;
    USED.contains(&name.as_str())
        .then(|| vec!["layout".to_owned(), part.to_owned(), name])
}

/// The page setup of a reference document comes with its line breaks.
fn without_blanks_in_section(events: Vec<Value>) -> Vec<Value> {
    let mut in_section = false;
    events
        .into_iter()
        .filter(|event| {
            if event[1] == "w:sectPr" {
                in_section = event[0] == "start";
            }
            let is_blank =
                event[0] == "text" && event[1].as_str().is_some_and(|text| text.trim().is_empty());
            !(in_section && is_blank)
        })
        .collect()
}

/// The events outside every element of this name.
fn without_element(events: Vec<Value>, name: &str) -> Vec<Value> {
    let mut depth = 0_usize;
    events
        .into_iter()
        .filter(|event| {
            let is_named = event[1] == name;
            if is_named && event[0] == "start" {
                depth += 1;
            }
            let is_kept = depth == 0;
            if is_named && event[0] == "end" {
                depth = depth.saturating_sub(1);
            }
            is_kept
        })
        .collect()
}

/// Flat text without fonts, named styles and page layouts. Automatic styles
/// stay if the text refers to them.
fn without_opendocument_look(events: Vec<Value>) -> Vec<Value> {
    let body = starts(&events)
        .find(|(_, name)| *name == "office:body")
        .map_or(events.len(), |(index, _)| index);
    let used: BTreeSet<String> = events[body..]
        .iter()
        .filter_map(|event| event[2].as_array())
        .flatten()
        .filter(|pair| {
            pair[0]
                .as_str()
                .is_some_and(|name| name.ends_with(":style-name"))
        })
        .filter_map(|pair| pair[1].as_str().map(str::to_owned))
        .collect();
    let mut events = events;
    for section in [
        "office:font-face-decls",
        "office:styles",
        "office:master-styles",
    ] {
        events = without_element(events, section);
    }
    // The namespaces that the root declares follow from the styles.
    for event in &mut events {
        if event[1] == "office:document"
            && let Some(attributes) = event.get_mut(2).and_then(Value::as_array_mut)
        {
            attributes.retain(|pair| {
                !pair[0]
                    .as_str()
                    .is_some_and(|name| name.starts_with("xmlns"))
            });
        }
    }
    let mut output = Vec::with_capacity(events.len());
    let mut is_automatic = false;
    let mut depth = 0_usize;
    let mut skipped_at = None;
    for event in events {
        let is_start = event[0] == "start";
        let is_end = event[0] == "end";
        if event[1] == "office:automatic-styles" {
            is_automatic = is_start;
            depth = 0;
            output.push(json!([event[0], event[1]]));
            continue;
        }
        if is_automatic {
            if is_start {
                let is_unused =
                    || attribute(&event, "style:name").is_none_or(|n| !used.contains(&n));
                if depth == 0 && is_unused() {
                    skipped_at = Some(depth);
                }
                depth += 1;
            }
            let is_skipped = skipped_at.is_some();
            if is_end {
                depth = depth.saturating_sub(1);
                if skipped_at == Some(depth) {
                    skipped_at = None;
                }
            }
            // White space between styles is layout of the file.
            if is_skipped || (event[0] == "text" && depth == 0) {
                continue;
            }
        }
        output.push(event);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::difference;
    use serde_json::{Value, json};

    fn compare(reference: Value, candidate: Value) -> Option<String> {
        let equal = |left: &Value, right: &Value| (left != right).then(|| "content".to_owned());
        difference("zip", reference, candidate, equal).unwrap()
    }

    fn package(size: &str, name: &str, text: &str) -> Value {
        json!({
            "word/document.xml": [["start", "w:t", []], ["text", text], ["end", "w:t"]],
            "word/styles.xml": [
                ["start", "w:style", [["w:styleId", "Title"], ["w:type", "paragraph"]]],
                ["start", "w:name", [["w:val", name]]],
                ["start", "w:sz", [["w:val", size]]],
            ],
        })
    }

    #[test]
    fn only_the_look_may_differ() {
        let reference = package("20", "Title", "text");
        assert_eq!(
            compare(reference.clone(), package("40", "Title", "text")),
            None
        );
        let content = compare(reference.clone(), package("20", "Title", "other"));
        assert_eq!(content.as_deref(), Some("content"));
        let styles = compare(reference.clone(), package("20", "Heading", "text"));
        assert!(styles.unwrap().contains("Title"));
        let mut more = package("20", "Title", "text");
        more["word/extra.xml"] = json!([]);
        assert!(compare(reference, more).is_some());
    }
}
