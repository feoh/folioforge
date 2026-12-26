//! Tables of contents for readers of either EPUB version.

use super::{
    chapters::FileIndex,
    metadata::Version,
    page::PageStyle,
    walk::{self, Rewrite},
    xml::{Node, element, parse, text_element},
};
use crate::html::{contents::Entry, markup::escape_text};
use crate::xml_doc::text_of;
use folio_core::model::{Attr, Inline};

const NESTING_LIMIT: usize = 512;

pub(super) struct Contents<'a> {
    pub entries: &'a [Entry],
    pub depth: i64,
    pub files: &'a FileIndex,
}

impl Contents<'_> {
    fn target(&self, entry: &Entry) -> String {
        format!("text/{}#{}", self.files.entry_file(entry), entry.identifier)
    }

    fn visible<'e>(&self, entries: &'e [Entry]) -> Vec<&'e Entry> {
        entries
            .iter()
            .filter(|entry| entry.level <= self.depth)
            .collect()
    }

    fn list(&self, style: &PageStyle<'_>, entries: &[Entry], next: &mut usize) -> Option<Node> {
        let entries = self.visible(entries);
        if entries.is_empty() {
            return None;
        }
        let mut items = Vec::with_capacity(entries.len());
        for entry in entries {
            *next += 1;
            let id = format!("toc-li-{next}");
            let mut label_inlines = without_links_and_notes(&entry.title);
            if style.version == Version::Epub2 {
                walk::inlines(&mut label_inlines, &mut OmitWrapper);
            }
            let mut label = style.inlines(&label_inlines);
            if trailing_line_break_needs_newline(&label_inlines) {
                label.push('\n');
            }
            if let Some(number) = &entry.number {
                let space = if label.is_empty() { "" } else { "\u{a0}" };
                label = format!(
                    "<span class=\"section-header-number\">{}</span>{space}{label}",
                    escape_text(number)
                );
            }
            let mut children = vec![element(
                "a",
                &[("href", &self.target(entry))],
                parse(&label),
            )];
            children.extend(self.list(style, &entry.children, next));
            items.push(element("li", &[("id", &id)], children));
        }
        Some(element("ol", &[("class", "toc")], items))
    }

    /// The body of the navigation page.
    pub(super) fn navigation(&self, style: &PageStyle<'_>, title: &str, landmarks: &str) -> String {
        let heading = text_element("h1", &[("id", "toc-title")], title);
        let mut children = vec![heading];
        let list = self.list(style, self.entries, &mut 0);
        children.push(list.unwrap_or_else(|| element("ol", &[("class", "toc")], Vec::new())));
        if style.version == Version::Epub3 {
            let attributes = [("epub:type", "toc"), ("role", "doc-toc"), ("id", "toc")];
            format!(
                "{}\n{landmarks}",
                element("nav", &attributes, children).compact()
            )
        } else {
            element("div", &[("id", "toc")], children).compact()
        }
    }

    fn points(&self, entries: &[Entry], next: &mut usize) -> Vec<Node> {
        let mut points = Vec::new();
        for entry in self.visible(entries) {
            let mut label = text_of(&entry.title);
            if let Some(number) = &entry.number {
                label = format!("{number} {label}");
            }
            let index = *next;
            *next += 1;
            let mut children = point_content(&label, &self.target(entry));
            children.append(&mut self.points(&entry.children, next));
            points.push(navigation_point(index, children));
        }
        points
    }

    pub(super) fn ncx(
        &self,
        identifier: &str,
        title: &str,
        page_title: Option<&str>,
        cover: Option<&str>,
    ) -> Node {
        let meta = |name: &str, content: &str| {
            element("meta", &[("name", name), ("content", content)], Vec::new())
        };
        let mut head = vec![
            meta("dtb:uid", identifier),
            meta("dtb:depth", "1"),
            meta("dtb:totalPageCount", "0"),
            meta("dtb:maxPageNumber", "0"),
        ];
        head.extend(cover.map(|cover| meta("cover", cover)));
        let mut points = Vec::new();
        if let Some(page_title) = page_title {
            points.push(navigation_point(
                0,
                point_content(page_title, "text/title_page.xhtml"),
            ));
        }
        points.append(&mut self.points(self.entries, &mut 1));
        element(
            "ncx",
            &[
                ("version", "2005-1"),
                ("xmlns", "http://www.daisy.org/z3986/2005/ncx/"),
            ],
            vec![
                element("head", &[], head),
                element("docTitle", &[], vec![text_element("text", &[], title)]),
                element("navMap", &[], points),
            ],
        )
    }
}

fn point_content(label: &str, target: &str) -> Vec<Node> {
    vec![
        element("navLabel", &[], vec![text_element("text", &[], label)]),
        element("content", &[("src", target)], Vec::new()),
    ]
}

fn navigation_point(index: usize, children: Vec<Node>) -> Node {
    element(
        "navPoint",
        &[("id", &format!("navPoint-{index}"))],
        children,
    )
}

/// Links to the special pages of an EPUB 3 book.
pub(super) fn landmarks(title_page: bool, contents: bool, cover: bool) -> String {
    let marks = [
        (
            title_page,
            "text/title_page.xhtml",
            "titlepage",
            "Title Page",
        ),
        (cover, "text/cover.xhtml", "cover", "Cover"),
        (contents, "#toc", "toc", "Table of Contents"),
    ]
    .into_iter()
    .filter(|(present, ..)| *present)
    .map(|(_, target, kind, label)| {
        format!(
            "    <li>\n      <a href=\"{target}\" epub:type=\"{kind}\">{label}</a>\n    </li>\n"
        )
    })
    .collect::<String>();
    if marks.is_empty() {
        return String::new();
    }
    format!(
        "<nav epub:type=\"landmarks\" id=\"landmarks\" hidden=\"hidden\">\n  <ol>\n{marks}  </ol>\n</nav>"
    )
}

fn is_navigation_whitespace(inline: &Inline) -> bool {
    match inline {
        Inline::Space | Inline::SoftBreak => true,
        Inline::Str(text) => text.chars().all(char::is_whitespace),
        _ => false,
    }
}

/// The shared HTML renderer trims a final newline after `LineBreak`; Pandoc keeps it after prior label content.
fn trailing_line_break_needs_newline(inlines: &[Inline]) -> bool {
    let mut end = inlines.len();
    while end > 0 && matches!(&inlines[end - 1], Inline::Str(text) if text.is_empty()) {
        end -= 1;
    }
    end > 0
        && matches!(&inlines[end - 1], Inline::LineBreak)
        && inlines[..end - 1]
            .iter()
            .any(|inline| !is_navigation_whitespace(inline))
}

struct OmitWrapper;

impl Rewrite for OmitWrapper {
    fn inline(&mut self, inline: &mut Inline) {
        if let Inline::Code(attr, _)
        | Inline::Link(attr, _, _)
        | Inline::Image(attr, _, _)
        | Inline::Span(attr, _) = inline
        {
            attr.key_values.retain(|(name, _)| name != "wrapper");
        }
    }
}

fn without_links_and_notes(inlines: &[Inline]) -> Vec<Inline> {
    fn strip(inlines: &[Inline], depth: usize) -> Vec<Inline> {
        if depth > NESTING_LIMIT {
            return Vec::new();
        }
        let nested = |children: &[Inline]| strip(children, depth + 1);
        inlines
            .iter()
            .filter_map(|inline| {
                Some(match inline {
                    Inline::Note(_) => return None,
                    Inline::Link(_, children, _) => Inline::Span(Attr::empty(), nested(children)),
                    Inline::Emph(children) => Inline::Emph(nested(children)),
                    Inline::Underline(children) => Inline::Underline(nested(children)),
                    Inline::Strong(children) => Inline::Strong(nested(children)),
                    Inline::Strikeout(children) => Inline::Strikeout(nested(children)),
                    Inline::Superscript(children) => Inline::Superscript(nested(children)),
                    Inline::Subscript(children) => Inline::Subscript(nested(children)),
                    Inline::SmallCaps(children) => Inline::SmallCaps(nested(children)),
                    Inline::Quoted(kind, children) => Inline::Quoted(*kind, nested(children)),
                    Inline::Cite(citations, children) => {
                        Inline::Cite(citations.clone(), nested(children))
                    }
                    Inline::Span(attr, children) => Inline::Span(attr.clone(), nested(children)),
                    other => other.clone(),
                })
            })
            .collect()
    }
    let mut result = strip(inlines, 0);
    // A single non-text inline loses boundary whitespace; mixed and plain-text labels keep it.
    let first = result
        .iter()
        .position(|inline| !is_navigation_whitespace(inline));
    let last = result
        .iter()
        .rposition(|inline| !is_navigation_whitespace(inline));
    if let (Some(first), Some(last)) = (first, last)
        && first == last
        && !matches!(&result[first], Inline::Str(_))
    {
        result = vec![result[first].clone()];
    }
    result
}
