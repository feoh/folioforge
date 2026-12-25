//! Which elements interrupt text, and which tags end an element whose own end
//! tag is missing.

use super::super::tags::Tag;

/// Block elements that end an open paragraph.
const PARAGRAPH_ENDING: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "dir",
    "div",
    "dl",
    "fieldset",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

/// Block elements that cannot occur in a paragraph, but do not end it.
const OTHER_BLOCKS: &[&str] = &[
    "body",
    "canvas",
    "caption",
    "case",
    "center",
    "col",
    "colgroup",
    "dd",
    "default",
    "details",
    "dt",
    "figcaption",
    "figure",
    "frameset",
    "head",
    "hgroup",
    "html",
    "isindex",
    "li",
    "main",
    "meta",
    "noframes",
    "output",
    "script",
    "summary",
    "switch",
    "tbody",
    "td",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
];

/// Elements that are part of a paragraph but separate loose text.
const EMBEDDED: &[&str] = &[
    "applet", "area", "audio", "button", "embed", "iframe", "map", "noscript", "object",
    "progress", "source", "track", "video",
];

pub(super) fn is_block_element(name: &str) -> bool {
    PARAGRAPH_ENDING.contains(&name)
        || OTHER_BLOCKS.contains(&name)
        || super::super::tags::is_docbook_block_element(name)
}

pub(super) fn is_embedded_element(name: &str) -> bool {
    EMBEDDED.contains(&name)
}

/// Whether `tag` ends `element`, although it is not its end tag.
pub(super) fn ends_element(tag: &Tag, element: &str) -> bool {
    match tag {
        Tag::Open(open) => start_tag_ends(&open.name, element),
        Tag::Close(name) => end_tag_ends(name, element),
        Tag::Text(_) | Tag::Comment(_) | Tag::Declaration(_) => false,
    }
}

fn start_tag_ends(name: &str, element: &str) -> bool {
    match element {
        "p" => PARAGRAPH_ENDING.contains(&name),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => matches!(
            name,
            "div" | "dl" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ol" | "p" | "table" | "ul"
        ),
        "li" => name == "li",
        "dt" | "dd" => matches!(name, "dt" | "dd"),
        "td" | "th" => matches!(name, "td" | "th" | "tr" | "tbody" | "tfoot" | "thead"),
        "tr" => matches!(name, "tr" | "tbody" | "tfoot" | "thead"),
        "thead" | "tbody" | "tfoot" => matches!(name, "tbody" | "tfoot" | "thead"),
        "a" => name == "a" || is_block_element(name),
        _ => !is_block_element(element) && is_block_element(name),
    }
}

fn end_tag_ends(name: &str, element: &str) -> bool {
    match element {
        "p" => is_block_element(name),
        "li" => matches!(name, "ul" | "ol"),
        "dt" | "dd" => name == "dl",
        "td" | "th" => matches!(name, "tr" | "tbody" | "tfoot" | "thead" | "table"),
        "tr" => matches!(name, "tbody" | "tfoot" | "thead" | "table"),
        "thead" | "tbody" | "tfoot" => name == "table",
        _ => false,
    }
}
