//! How a style shows each kind of token.

use super::{TokenKind, css};
use crate::opendocument::highlight_token_colors;

/// The appearance of one kind of token. Colors are `#rrggbb`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Look {
    pub color: Option<&'static str>,
    pub background: Option<&'static str>,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
}

/// The look of a token in a built-in style, with the colors of the style
/// where the token has none.
pub(crate) fn look(style: &str, kind: TokenKind) -> Look {
    look_of_macro(style, kind.latex_macro())
}

/// Like [`look`], for the name that a token has in macros and styles.
pub(crate) fn look_of_macro(style: &str, name: &str) -> Look {
    // Macro names are the names of the tokens with `Tok` at the end.
    let token = name.trim_end_matches("Tok");
    let (color, background) = css::text_colors(style);
    let entry = highlight_token_colors(style, token).unwrap_or_default();
    let mut fields = entry.split(' ');
    let mut field = || fields.next().filter(|field| *field != "-");
    let own_color = field().filter(|color| color.starts_with('#'));
    let own_background = field().filter(|color| color.starts_with('#'));
    let flags = field().unwrap_or_default();
    Look {
        color: own_color.or(color),
        background: own_background.or(background),
        bold: flags.contains('b'),
        italic: flags.contains('i'),
        underlined: flags.contains('u'),
    }
}

/// The color behind all code in a built-in style.
pub(crate) fn background(style: &str) -> Option<&'static str> {
    css::text_colors(style).1
}

/// The look of line numbers in a built-in style.
pub(crate) fn line_number_look(style: &str) -> Look {
    let (color, background) = css::text_colors(style);
    let (own_color, own_background) = css::line_number_colors(style);
    Look {
        color: own_color.or(color),
        background: own_background.or(background),
        ..Look::default()
    }
}

/// Settings of a terminal for a look: the closest of its sixteen colors, and
/// the weight, slant and line of the text.
pub(crate) fn terminal_settings(look: Look) -> String {
    /// Red, green and blue of the colors 0 to 15.
    const PALETTE: [[i32; 3]; 16] = [
        [0, 0, 0],
        [128, 0, 0],
        [0, 128, 0],
        [128, 128, 0],
        [0, 0, 128],
        [128, 0, 128],
        [0, 128, 128],
        [192, 192, 192],
        [128, 128, 128],
        [255, 0, 0],
        [0, 255, 0],
        [255, 255, 0],
        [0, 0, 255],
        [255, 0, 255],
        [0, 255, 255],
        [255, 255, 255],
    ];
    let closest = |color: &str| {
        let value = i32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0);
        let parts = [value >> 16, value >> 8 & 0xff, value & 0xff];
        (0..PALETTE.len() as i32)
            .min_by_key(|index| {
                let candidate = PALETTE[*index as usize];
                parts
                    .iter()
                    .zip(candidate)
                    .map(|(part, other)| (part - other).abs())
                    .sum::<i32>()
            })
            .map_or(0, |index| if index < 8 { index } else { index + 52 })
    };
    let mut settings = Vec::new();
    settings.extend(look.color.map(|color| 30 + closest(color)));
    settings.extend(look.background.map(|color| 40 + closest(color)));
    settings.push(if look.bold { 1 } else { 22 });
    settings.push(if look.italic { 3 } else { 23 });
    settings.push(if look.underlined { 4 } else { 24 });
    let settings = settings
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(";");
    let reset = if look.color.is_none() && look.background.is_none() {
        "\x1b[0m"
    } else {
        ""
    };
    format!("{reset}\x1b[{settings}m")
}

#[cfg(test)]
mod tests {
    use super::{look, terminal_settings};
    use crate::highlight::TokenKind;

    #[test]
    fn terminal_settings_match_pandoc() {
        for (style, kind, expected) in [
            ("pygments", TokenKind::Normal, "\x1b[0m\x1b[22;23;24m"),
            ("pygments", TokenKind::Keyword, "\x1b[32;1;23;24m"),
            ("tango", TokenKind::Number, "\x1b[94;107;22;23;24m"),
            ("zenburn", TokenKind::Operator, "\x1b[97;40;22;23;24m"),
            ("monochrome", TokenKind::Comment, "\x1b[0m\x1b[22;3;24m"),
        ] {
            assert_eq!(terminal_settings(look(style, kind)), expected, "{style}");
        }
    }
}
