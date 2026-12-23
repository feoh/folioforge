//! Styles for highlighted code.

use crate::registry::{FormatOptions, SyntaxHighlighting};

pub(super) fn stylesheet(options: &FormatOptions) -> &'static str {
    let style = match &options.syntax_highlighting {
        SyntaxHighlighting::Style(style) => style.as_str(),
        _ => "pygments",
    };
    crate::highlight::html_stylesheet(style)
}
