//! The pages of a book.

use super::metadata::{Version, plain_text, values};
use crate::html::{
    markup::{Markup, escape_attribute, escape_text},
    render::Renderer,
};
use crate::{registry::FormatOptions, writer::WrapMode};
use folio_core::model::{Block, Document, Inline, MetaValue};

/// What all pages of a book have in common.
pub(super) struct PageStyle<'a> {
    pub version: Version,
    pub language: &'a str,
    /// Paths below the directory of the package document.
    pub stylesheets: &'a [String],
    pub options: &'a FormatOptions,
    /// Markup from the command line for the head of every page.
    pub head: String,
    /// Markup around the body of chapters and of the navigation.
    pub before: String,
    pub after: String,
}

#[derive(Default)]
pub(super) struct Page<'a> {
    pub title: &'a str,
    /// Role of the page's content in the book.
    pub body_type: &'a str,
    pub body_id: &'a str,
    /// Path from the page to the directory of the package document.
    pub root: &'a str,
    pub direction: Option<&'a str>,
    pub head: &'a str,
    pub highlighting: bool,
    pub citations: Option<String>,
    pub has_includes: bool,
    pub body: &'a str,
}

impl PageStyle<'_> {
    pub(super) fn renderer(&self) -> Renderer<'_> {
        let html5 = self.version == Version::Epub3;
        let format = if html5 { "epub3" } else { "epub2" };
        Renderer::new(format, html5, None, self.options)
    }

    pub(super) fn inlines(&self, inlines: &[Inline]) -> String {
        let mut out = Markup::default();
        self.renderer().inlines(inlines, &mut out);
        out.render(WrapMode::None, 0)
    }

    pub(super) fn page(&self, page: &Page<'_>) -> String {
        let html5 = self.version == Version::Epub3;
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        out.push_str(if html5 {
            "<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\""
        } else {
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.1//EN\" \"http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd\">\n<html xmlns=\"http://www.w3.org/1999/xhtml\""
        });
        let language = escape_attribute(self.language);
        out.push_str(&format!(" lang=\"{language}\" xml:lang=\"{language}\""));
        if let Some(direction) = page.direction {
            out.push_str(&format!(" dir=\"{}\"", escape_attribute(direction)));
        }
        out.push_str(">\n<head>\n");
        out.push_str(if html5 {
            "  <meta charset=\"utf-8\" />\n"
        } else {
            "  <meta http-equiv=\"Content-Type\" content=\"text/html; charset=utf-8\" />\n  <meta http-equiv=\"Content-Style-Type\" content=\"text/css\" />\n"
        });
        out.push_str(&format!(
            "  <meta name=\"generator\" content=\"folioforge\" />\n  <title>{}</title>\n",
            escape_text(page.title)
        ));
        out.push_str(if html5 {
            "  <style>\n"
        } else {
            "  <style type=\"text/css\">\n"
        });
        if let Some(css) = &page.citations {
            // Without a line end, as in the reference.
            let css: Vec<_> = css.lines().map(|line| format!("    {line}")).collect();
            out.push_str(&css.join("\n"));
        }
        if page.highlighting {
            for line in
                crate::highlight::css::stylesheet(super::highlighting::style(self.options)).lines()
            {
                out.push_str(&format!("    {line}\n"));
            }
        }
        out.push_str("  </style>\n");
        for path in self.stylesheets {
            out.push_str(&format!(
                "  <link rel=\"stylesheet\" type=\"text/css\" href=\"{}{}\" />\n",
                page.root,
                escape_attribute(path)
            ));
        }
        for head in [page.head, &self.head] {
            if !head.is_empty() {
                out.push_str(&format!("  {head}\n"));
            }
        }
        out.push_str("</head>\n<body");
        if !page.body_id.is_empty() {
            out.push_str(&format!(" id=\"{}\"", page.body_id));
        }
        if html5 && !page.body_type.is_empty() {
            out.push_str(&format!(" epub:type=\"{}\"", page.body_type));
        }
        out.push_str(">\n");
        let include = |markup: &'_ str| {
            if page.has_includes && !markup.is_empty() {
                format!("{markup}\n")
            } else {
                String::new()
            }
        };
        out.push_str(&include(&self.before));
        if !page.body.is_empty() {
            out.push_str(page.body);
            out.push('\n');
        }
        out.push_str(&include(&self.after));
        out.push_str("</body>\n</html>\n");
        out
    }

    /// A metadata value as markup. Lists run together, and structured values
    /// show only that they exist.
    fn value(&self, value: &MetaValue) -> String {
        match value {
            MetaValue::String(text) => escape_text(text),
            MetaValue::Bool(true) | MetaValue::Map(_) => "true".into(),
            MetaValue::Bool(false) => String::new(),
            MetaValue::Inlines(inlines) => self.blocks(&[Block::Plain(inlines.clone())]),
            MetaValue::Blocks(blocks) => self.blocks(blocks),
            MetaValue::List(values) => values.iter().map(|value| self.value(value)).collect(),
        }
    }

    fn blocks(&self, blocks: &[Block]) -> String {
        let mut out = Markup::default();
        self.renderer().blocks(blocks, &mut out);
        out.render(WrapMode::Auto, usize::MAX)
    }

    pub(super) fn title_page_body(&self, document: &Document, abstract_title: &str) -> String {
        let field = |name: &str| document.metadata.get(name);
        let mut lines = Vec::new();
        for title in values(field("title")) {
            let (class, text) = self.typed(title, "type", "title");
            lines.push(format!("  <h1 class=\"{class}\">{text}</h1>"));
        }
        if let Some(subtitle) = field("subtitle") {
            lines.push(format!(
                "  <p class=\"subtitle\">{}</p>",
                self.value(subtitle)
            ));
        }
        for author in values(field("author")) {
            lines.push(format!("  <p class=\"author\">{}</p>", self.value(author)));
        }
        for creator in values(field("creator")) {
            let (role, text) = match creator {
                MetaValue::Map(fields) => (
                    fields.get("role").map(plain_text).unwrap_or_default(),
                    fields
                        .get("text")
                        .map(|text| self.value(text))
                        .unwrap_or_default(),
                ),
                _ => (String::new(), String::new()),
            };
            lines.push(format!(
                "  <p class=\"{}\">{text}</p>",
                escape_attribute(&role)
            ));
        }
        for name in ["publisher", "date"] {
            if let Some(value) = field(name) {
                lines.push(format!("  <p class=\"{name}\">{}</p>", self.value(value)));
            }
        }
        if let Some(rights) = field("rights") {
            lines.push(format!(
                "  <div class=\"rights\">{}</div>",
                self.value(rights)
            ));
        }
        if let Some(summary) = field("abstract") {
            let title = field("abstract-title")
                .map_or_else(|| escape_text(abstract_title), |title| self.value(title));
            lines.push(format!(
                "<div class=\"abstract\">\n<div class=\"abstract-title\">{title}</div>\n{}\n</div>",
                self.value(summary)
            ));
        }
        if self.version == Version::Epub3 {
            lines.insert(
                0,
                "<section epub:type=\"titlepage\" class=\"titlepage\">".into(),
            );
            lines.push("</section>".into());
        }
        lines.join("\n")
    }

    /// The class and text of a title that may have a type.
    fn typed(&self, value: &MetaValue, kind: &str, default: &str) -> (String, String) {
        if let MetaValue::Map(fields) = value {
            let text = fields.get("text");
            let decides = match self.version {
                Version::Epub2 => text,
                Version::Epub3 => fields.get(kind),
            };
            if decides.is_some() {
                return (
                    escape_attribute(&fields.get(kind).map(plain_text).unwrap_or_default()),
                    text.map(|text| self.value(text)).unwrap_or_default(),
                );
            }
        }
        (default.to_owned(), self.value(value))
    }

    /// Markup that the document adds to the head of its title page.
    pub(super) fn document_head(&self, document: &Document) -> String {
        values(document.metadata.get("header-includes"))
            .into_iter()
            .map(|value| self.value(value))
            .collect::<Vec<_>>()
            .join("\n  ")
    }
}
