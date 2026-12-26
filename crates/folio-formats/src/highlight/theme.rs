//! Parsed KDE syntax-highlighting themes selected with `--syntax-highlighting`.

use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::fmt;

/// A theme file's ordered text styles, retained independently of its path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HighlightTheme {
    pub(crate) text_color: Option<String>,
    pub(crate) background_color: Option<String>,
    pub(crate) line_number_color: Option<String>,
    pub(crate) line_number_background_color: Option<String>,
    pub(crate) text_styles: Vec<(String, ThemeTextStyle)>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
pub(crate) struct ThemeTextStyle {
    #[serde(rename = "text-color")]
    pub(crate) text_color: Option<String>,
    #[serde(rename = "background-color")]
    pub(crate) background_color: Option<String>,
    pub(crate) bold: Option<bool>,
    pub(crate) italic: Option<bool>,
    pub(crate) underline: Option<bool>,
}

impl ThemeTextStyle {
    pub(crate) fn css_declarations(&self) -> String {
        let mut declarations = String::new();
        for (property, color) in [
            ("color", self.text_color.as_deref()),
            ("background-color", self.background_color.as_deref()),
        ] {
            if let Some(color) = color {
                declarations.push_str(&format!(" {property}: {color};"));
            }
        }
        for (enabled, declaration) in [
            (self.bold, " font-weight: bold;"),
            (self.italic, " font-style: italic;"),
            (self.underline, " text-decoration: underline;"),
        ] {
            if enabled == Some(true) {
                declarations.push_str(declaration);
            }
        }
        declarations
    }
}

#[derive(Deserialize)]
struct ThemeFile {
    #[serde(rename = "text-color")]
    text_color: Option<String>,
    #[serde(rename = "background-color")]
    background_color: Option<String>,
    #[serde(rename = "line-number-color")]
    line_number_color: Option<String>,
    #[serde(rename = "line-number-background-color")]
    line_number_background_color: Option<String>,
    #[serde(rename = "text-styles")]
    text_styles: OrderedStyles,
}

struct OrderedStyles(Vec<(String, ThemeTextStyle)>);

impl<'de> Deserialize<'de> for OrderedStyles {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct StylesVisitor;

        impl<'de> Visitor<'de> for StylesVisitor {
            type Value = OrderedStyles;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a map of syntax-highlighting text styles")
            }

            fn visit_map<M>(self, mut map: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let mut styles = Vec::new();
                while let Some(style) = map.next_entry()? {
                    styles.push(style);
                }
                Ok(OrderedStyles(styles))
            }
        }

        deserializer.deserialize_map(StylesVisitor)
    }
}

/// Parse a KDE theme, validating its color fields before it reaches a writer.
pub fn parse_theme(source: &str) -> Result<HighlightTheme, String> {
    let theme: ThemeFile = serde_json::from_str(source).map_err(|_| "invalid theme".to_owned())?;
    let mut text_styles = theme.text_styles.0;
    for (_, style) in &mut text_styles {
        normalize_color(&mut style.text_color)?;
        normalize_color(&mut style.background_color)?;
    }
    let mut text_color = theme.text_color;
    let mut background_color = theme.background_color;
    let mut line_number_color = theme.line_number_color;
    let mut line_number_background_color = theme.line_number_background_color;
    normalize_color(&mut text_color)?;
    normalize_color(&mut background_color)?;
    normalize_color(&mut line_number_color)?;
    normalize_color(&mut line_number_background_color)?;
    Ok(HighlightTheme {
        text_color,
        background_color,
        line_number_color,
        line_number_background_color,
        text_styles,
    })
}

fn normalize_color(color: &mut Option<String>) -> Result<(), String> {
    if let Some(value) = color {
        *value = theme_color(value)?;
    }
    Ok(())
}

fn theme_color(color: &str) -> Result<String, String> {
    let Some(hex) = color.strip_prefix('#') else {
        return Err("invalid theme color".into());
    };
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid theme color".into());
    }
    Ok(format!("#{}", &hex[hex.len() - 6..]))
}
