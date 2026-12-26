//! Stylesheets for highlighted code in HTML.

use crate::highlight::HighlightTheme;
use crate::opendocument::highlight_token_colors;
use std::collections::HashMap;

// The fixed rules are from skylighting-format-blaze-html 0.1.3 (BSD-3-Clause,
// see LICENSES.md).
const LAYOUT: &str = r#"html { -webkit-text-size-adjust: 100%; }
pre > code.sourceCode { white-space: pre; position: relative; }
pre > code.sourceCode > span { display: inline-block; line-height: 1.25; }
pre > code.sourceCode > span:empty { height: 1.2em; }
.sourceCode { overflow: visible; }
code.sourceCode > span { color: inherit; text-decoration: inherit; }
div.sourceCode { margin: 1em 0; }
pre.sourceCode { margin: 0; }
@media screen {
div.sourceCode { overflow: auto; }
}
@media print {
pre > code.sourceCode { white-space: pre-wrap; }
pre > code.sourceCode > span { text-indent: -5em; padding-left: 5em; }
}
pre.numberSource code
  { counter-reset: source-line 0; }
pre.numberSource code > span
  { position: relative; left: -4em; counter-increment: source-line; }
pre.numberSource code > span > a:first-child::before
  { content: counter(source-line);
    position: relative; left: -1em; text-align: right; vertical-align: baseline;
    border: none; display: inline-block;
    -webkit-touch-callout: none; -webkit-user-select: none;
    -khtml-user-select: none; -moz-user-select: none;
    -ms-user-select: none; user-select: none;
    padding: 0 4px; width: 4em;"#;
const LINE_ANCHORS: &str = r#"@media screen {
pre > code.sourceCode > span > a:first-child::before { text-decoration: underline; }
}"#;

pub(super) struct Style {
    pub(super) name: &'static str,
    pub(super) text: Option<&'static str>,
    pub(super) background: Option<&'static str>,
    pub(super) line_number: Option<&'static str>,
    pub(super) line_number_background: Option<&'static str>,
    /// Tokens that have a rule although it sets nothing.
    plain_tokens: &'static [&'static str],
    /// Whether the color table repeats the text color for tokens without one.
    repeats_text_color: bool,
}

const fn style(name: &'static str, plain_tokens: &'static [&'static str]) -> Style {
    Style {
        name,
        text: None,
        background: None,
        line_number: None,
        line_number_background: None,
        plain_tokens,
        repeats_text_color: false,
    }
}

const STYLES: &[Style] = &[
    Style {
        line_number: Some("#aaaaaa"),
        ..style("pygments", &["ex"])
    },
    Style {
        background: Some("#f8f8f8"),
        line_number: Some("#aaaaaa"),
        ..style("tango", &["ex", "im"])
    },
    Style {
        text: Some("#bdae9d"),
        background: Some("#2a211c"),
        line_number: Some("#bdae9d"),
        line_number_background: Some("#2a211c"),
        repeats_text_color: true,
        ..style("espresso", &["at", "bu", "cn", "ex", "im", "op", "va"])
    },
    Style {
        text: Some("#cccccc"),
        background: Some("#303030"),
        repeats_text_color: true,
        ..style("zenburn", &["at", "bu", "ex", "im", "va"])
    },
    Style {
        text: Some("#1f1c1b"),
        background: Some("#ffffff"),
        line_number: Some("#a0a0a0"),
        line_number_background: Some("#ffffff"),
        ..style("kate", &[])
    },
    style("monochrome", &[]),
    Style {
        text: Some("#cfcfc2"),
        background: Some("#232629"),
        line_number: Some("#7a7c7d"),
        line_number_background: Some("#232629"),
        ..style("breezedark", &[])
    },
    Style {
        line_number: Some("#aaaaaa"),
        ..style("haddock", &["at", "bu", "cn", "ex", "im", "op", "va"])
    },
];

/// Class and name of each token, in the order of their rules.
const TOKENS: [(&str, &str); 31] = [
    ("", "Normal"),
    ("al", "Alert"),
    ("an", "Annotation"),
    ("at", "Attribute"),
    ("bn", "BaseN"),
    ("bu", "BuiltIn"),
    ("cf", "ControlFlow"),
    ("ch", "Char"),
    ("cn", "Constant"),
    ("co", "Comment"),
    ("cv", "CommentVar"),
    ("do", "Documentation"),
    ("dt", "DataType"),
    ("dv", "DecVal"),
    ("er", "Error"),
    ("ex", "Extension"),
    ("fl", "Float"),
    ("fu", "Function"),
    ("im", "Import"),
    ("in", "Information"),
    ("kw", "Keyword"),
    ("op", "Operator"),
    ("ot", "Other"),
    ("pp", "Preprocessor"),
    ("re", "RegionMarker"),
    ("sc", "SpecialChar"),
    ("ss", "SpecialString"),
    ("st", "String"),
    ("va", "Variable"),
    ("vs", "VerbatimString"),
    ("wa", "Warning"),
];

/// One of the built-in styles, or the default one.
pub(super) fn style_named(name: &str) -> &'static Style {
    STYLES
        .iter()
        .find(|style| style.name == name)
        .unwrap_or(&STYLES[0])
}

/// The rules for a built-in style, or for the default style.
pub(crate) fn rules(name: &str) -> String {
    built_in_rules(name)
}

/// The rules for a parsed KDE theme file.
pub(crate) fn theme_rules(theme: &HighlightTheme) -> String {
    let mut styles = HashMap::new();
    for (name, style) in &theme.text_styles {
        let (class, token) = theme_token(name);
        styles
            .entry(class)
            .or_insert((token, style.css_declarations()));
    }
    let mut css = base_rules_with(
        theme.text_color.as_deref(),
        theme.background_color.as_deref(),
        theme.line_number_color.as_deref(),
        theme.line_number_background_color.as_deref(),
    );
    for (class, token) in TOKENS {
        if let Some((_, declarations)) = styles.get(class) {
            let dot = if class.is_empty() { "" } else { "." };
            css.push_str(&format!(
                "code span{dot}{class} {{{declarations} }} /* {token} */\n"
            ));
        }
    }
    css
}

fn theme_token(name: &str) -> (&'static str, &'static str) {
    TOKENS
        .iter()
        .find(|(_, token)| *token == name)
        .copied()
        .unwrap_or(("ot", "Other"))
}

fn built_in_rules(name: &str) -> String {
    let style = style_named(name);
    let mut css = base_rules(style);
    for (class, token) in TOKENS {
        let entry = highlight_token_colors(style.name, token).unwrap_or_default();
        let entry = match style.text {
            Some(text) if style.repeats_text_color => entry.replacen(text, "-", 1),
            _ => entry.to_owned(),
        };
        let declarations = declarations(&entry);
        if declarations.is_empty() && !style.plain_tokens.contains(&class) {
            continue;
        }
        let dot = if class.is_empty() { "" } else { "." };
        css.push_str(&format!(
            "code span{dot}{class} {{{declarations} }} /* {token} */\n"
        ));
    }
    css
}

fn base_rules(style: &Style) -> String {
    base_rules_with(
        style.text,
        style.background,
        style.line_number,
        style.line_number_background,
    )
}

fn base_rules_with(
    text: Option<&str>,
    background: Option<&str>,
    line_number: Option<&str>,
    line_number_background: Option<&str>,
) -> String {
    let mut css = format!("{LAYOUT}\n");
    for (property, color) in [
        ("background-color", line_number_background),
        ("color", line_number),
    ] {
        if let Some(color) = color {
            css.push_str(&format!("    {property}: {color};\n"));
        }
    }
    let border = line_number
        .map(|color| format!(" border-left: 1px solid {color};"))
        .unwrap_or_default();
    let declaration = |property: &str, color: Option<&str>| {
        color
            .map(|color| format!("{property}: {color};"))
            .unwrap_or_default()
    };
    css.push_str(&format!(
        "  }}\npre.numberSource {{ margin-left: 3em;{border}  padding-left: 4px; }}\ndiv.sourceCode\n  {{ {} {} }}\n{LINE_ANCHORS}\n",
        declaration("color", text),
        declaration("background-color", background),
    ));
    css
}

/// The colors of line numbers and their background in one of the built-in
/// styles.
pub(super) fn line_number_colors(name: &str) -> (Option<&'static str>, Option<&'static str>) {
    STYLES
        .iter()
        .find(|style| style.name == name)
        .map_or((None, None), |style| {
            (style.line_number, style.line_number_background)
        })
}

/// The colors of text and background in one of the built-in styles.
pub(super) fn text_colors(name: &str) -> (Option<&'static str>, Option<&'static str>) {
    STYLES
        .iter()
        .find(|style| style.name == name)
        .map_or((None, None), |style| (style.text, style.background))
}

/// Declarations for a color, a background and the letters `b`, `i` and `u`.
fn declarations(entry: &str) -> String {
    let mut fields = entry.split(' ');
    let mut declarations = String::new();
    for property in ["color", "background-color"] {
        if let Some(color) = fields.next().filter(|color| color.starts_with('#')) {
            declarations.push_str(&format!(" {property}: {color};"));
        }
    }
    let flags = fields.next().unwrap_or_default();
    for (flag, declaration) in [
        ('b', " font-weight: bold;"),
        ('i', " font-style: italic;"),
        ('u', " text-decoration: underline;"),
    ] {
        if flags.contains(flag) {
            declarations.push_str(declaration);
        }
    }
    declarations
}

#[cfg(test)]
mod tests {
    use super::{STYLES, TOKENS, rules};

    #[test]
    fn every_built_in_style_has_rules() {
        for style in STYLES {
            assert!(crate::highlight::is_supported_style(style.name));
            let css = rules(style.name);
            assert!(css.contains("code span.co {"), "{}", style.name);
            assert_eq!(css.matches('{').count(), css.matches('}').count());
        }
    }

    #[test]
    fn token_classes_are_in_order() {
        assert!(TOKENS.is_sorted());
    }

    #[test]
    fn colors_and_emphasis_come_from_the_style() {
        let css = rules("pygments");
        assert!(css.contains("code span.kw { color: #007020; font-weight: bold; } /* Keyword */"));
        assert!(css.contains("code span.ex { } /* Extension */"));
        assert!(!css.contains("RegionMarker"));
    }
}
