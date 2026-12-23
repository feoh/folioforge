//! The style for highlighted code that the options select.

use crate::registry::{FormatOptions, SyntaxHighlighting};

pub(super) fn style(options: &FormatOptions) -> &str {
    match &options.syntax_highlighting {
        SyntaxHighlighting::Style(style) => style,
        _ => "pygments",
    }
}
