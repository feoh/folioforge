//! What a document may not hand to a PDF engine. Engines have no sandbox: what
//! a stylesheet or a script names, they read from disk or fetch.

use super::Intermediate;
use crate::walk::{self, Part};
use folio_core::model::{Attr, DiagnosticCode, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;

/// Fields that name files or hold code.
fn is_unsafe_field(intermediate: Intermediate, name: &str) -> bool {
    match intermediate {
        Intermediate::Html => matches!(name, "css" | "highlighting-css" | "math"),
        // The template passes these to Lua.
        Intermediate::Latex => name.ends_with("fontfallback"),
        Intermediate::Beamer => {
            name.ends_with("fontfallback")
                || matches!(name, "background-image" | "logo" | "titlegraphic")
        }
        Intermediate::Typst => matches!(name, "csl" | "template"),
        Intermediate::Context | Intermediate::Ms => false,
    }
}

/// Fields that the HTML template writes into its stylesheet.
fn is_style_field(name: &str) -> bool {
    matches!(
        name,
        "csl-entry-spacing"
            | "fontsize"
            | "linestretch"
            | "mainfont"
            | "margin-bottom"
            | "margin-left"
            | "margin-right"
            | "margin-top"
            | "maxwidth"
            | "monofont"
    ) || name.contains("color")
}

/// Whether CSS can refer to a file or an address. Only a function or an
/// at-rule can, and a backslash can disguise either.
fn may_refer(css: &str) -> bool {
    const HARMLESS: &[&str] = &[
        "calc",
        "clamp",
        "hsl",
        "hsla",
        "hwb",
        "lab",
        "lch",
        "light-dark",
        "max",
        "min",
        "oklab",
        "oklch",
        "rgb",
        "rgba",
        "var",
    ];
    css.contains(['\\', '@', '<', '{', '}'])
        || css.match_indices('(').any(|(at, _)| {
            let before = &css[..at];
            let start = before
                .rfind(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-')
                .map_or(0, |at| {
                    at + before[at..].chars().next().map_or(1, char::len_utf8)
                });
            let name = before[start..].to_ascii_lowercase();
            !HARMLESS.contains(&name.as_str())
        })
}

/// The text of a style field, or `None` if it is more than text.
pub(super) fn style_text(value: &MetaValue) -> Option<String> {
    match value {
        MetaValue::Bool(_) => Some(String::new()),
        MetaValue::String(text) => Some(text.clone()),
        MetaValue::Inlines(content) => inline_text(content),
        MetaValue::List(values) => values.iter().map(style_text).collect(),
        MetaValue::Map(_) | MetaValue::Blocks(_) => None,
    }
}

fn inline_text(content: &[Inline]) -> Option<String> {
    content
        .iter()
        .map(|inline| match inline {
            Inline::Str(text) => Some(text.clone()),
            Inline::Space | Inline::SoftBreak => Some(" ".to_owned()),
            Inline::Quoted(_, content) => inline_text(content),
            _ => None,
        })
        .collect()
}

/// Whether an HTML attribute can hold a script, or an address that an engine
/// opens. The address of a link is not among the attributes; its relation is,
/// since WeasyPrint attaches the file behind one with `rel="attachment"`.
fn may_act(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("on")
        || matches!(
            name.as_str(),
            "action"
                | "data"
                | "formaction"
                | "href"
                | "http-equiv"
                | "imagesrcset"
                | "manifest"
                | "ping"
                | "poster"
                | "rel"
                | "src"
                | "srcdoc"
                | "srcset"
        )
}

/// Leave out what could make the engine read files or use the network. Fields
/// that the user set on the command line, in `trusted`, stay.
pub(super) fn without_outside_references(
    document: &Document,
    trusted: &[(String, MetaValue)],
    intermediate: Intermediate,
    context: &mut ConversionContext,
) -> Document {
    let mut document = document.clone();
    let mut dropped = Vec::new();
    document.metadata.retain(|name, value| {
        let is_unsafe = is_unsafe_field(intermediate, name)
            || intermediate == Intermediate::Html
                && is_style_field(name)
                && style_text(value).is_none_or(|css| may_refer(&css));
        let keep = !is_unsafe || trusted.iter().any(|(field, _)| field == name);
        if !keep {
            dropped.push(format!("metadata field {name:?}"));
        }
        keep
    });
    if intermediate == Intermediate::Html {
        let mut styles = 0;
        let mut active = 0;
        let mut check = |attr: &mut Attr| {
            let before = attr.key_values.len();
            // The width of a column goes into its style.
            attr.key_values.retain(|(name, value)| {
                !["style", "width", "height"]
                    .iter()
                    .any(|style| name.eq_ignore_ascii_case(style))
                    || !may_refer(value)
            });
            styles += before - attr.key_values.len();
            let before = attr.key_values.len();
            attr.key_values.retain(|(name, _)| !may_act(name));
            active += before - attr.key_values.len();
        };
        walk::document(&mut document, &mut |part| match part {
            Part::FigureAttributes(attr)
            | Part::BlockAttributes(attr)
            | Part::Inline(
                Inline::Span(attr, _)
                | Inline::Link(attr, _, _)
                | Inline::Image(attr, _, _)
                | Inline::Code(attr, _),
            ) => check(attr),
            Part::Inline(_) | Part::RawBlock(..) => {}
        });
        if styles > 0 {
            dropped.push(format!("{styles} style attribute(s)"));
        }
        if active > 0 {
            dropped.push(format!("{active} attribute(s) with a script or an address"));
        }
    }
    for what in dropped {
        context.warn(
            DiagnosticCode::ResourceDenied,
            format!("left out {what}, which could make the PDF engine read other files"),
            None,
        );
    }
    document
}

#[cfg(test)]
mod tests {
    use super::may_refer;

    #[test]
    fn only_plain_css_is_harmless() {
        for css in [
            "red",
            "#1a1a1a",
            "12pt",
            "rgb(1, 2, 3)",
            "calc(1em + 2px)",
            "color: red; width: 50%",
            "Gill Sans, 'Noto Serif'",
        ] {
            assert!(!may_refer(css), "{css}");
        }
        for css in [
            "url(http://a.example/x)",
            "red; background: URL(x)",
            "u\\72l(x)",
            "@import 'x'",
            "image-set('x' 1x)",
            "é(x)",
            "url/**/(x)",
            "rgb(url(x))",
            "x} body {color: red",
        ] {
            assert!(may_refer(css), "{css}");
        }
    }
}
