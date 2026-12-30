//! How a style or a theme shows each kind of token.

use super::theme::ThemeTextStyle;
use super::{TokenKind, css};
use crate::opendocument::highlight_token_colors;
use crate::registry::SyntaxHighlighting;

/// The appearance of one kind of token. Colors are `#rrggbb`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Look<'a> {
    pub color: Option<&'a str>,
    pub background: Option<&'a str>,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
}

/// The colors of a built-in style or a theme file, and the looks of its
/// tokens.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Palette<'a> {
    pub text: Option<&'a str>,
    pub background: Option<&'a str>,
    pub line_number: Option<&'a str>,
    pub line_number_background: Option<&'a str>,
    tokens: TokenLooks<'a>,
}

#[derive(Clone, Copy, Debug)]
enum TokenLooks<'a> {
    BuiltIn(&'a str),
    Theme(&'a [(String, ThemeTextStyle)]),
}

impl<'a> Palette<'a> {
    /// The selected style or theme, or pygments if neither is.
    pub(crate) fn of(highlighting: &'a SyntaxHighlighting) -> Self {
        match highlighting {
            SyntaxHighlighting::Style(name) => Self::built_in(name),
            SyntaxHighlighting::Theme(theme) => Self {
                text: theme.text_color.as_deref(),
                background: theme.background_color.as_deref(),
                line_number: theme.line_number_color.as_deref(),
                line_number_background: theme.line_number_background_color.as_deref(),
                tokens: TokenLooks::Theme(&theme.text_styles),
            },
            _ => Self::built_in("pygments"),
        }
    }

    fn built_in(name: &'a str) -> Self {
        let style = css::style_named(name);
        Self {
            text: style.text,
            background: style.background,
            line_number: style.line_number,
            line_number_background: style.line_number_background,
            tokens: TokenLooks::BuiltIn(style.name),
        }
    }

    /// What the style itself says about a token, by its name without `Tok`.
    pub(crate) fn own_look(&self, token: &str) -> Look<'a> {
        match self.tokens {
            TokenLooks::BuiltIn(style) => {
                let entry = highlight_token_colors(style, token).unwrap_or_default();
                let mut fields = entry.split(' ');
                let mut color = || fields.next().filter(|color| color.starts_with('#'));
                let (color, background) = (color(), color());
                let flags = fields.next().unwrap_or_default();
                Look {
                    color,
                    background,
                    bold: flags.contains('b'),
                    italic: flags.contains('i'),
                    underlined: flags.contains('u'),
                }
            }
            TokenLooks::Theme(styles) => styles
                .iter()
                .find(|(name, _)| css::theme_token(name).1 == token)
                .map(|(_, style)| Look {
                    color: style.text_color.as_deref(),
                    background: style.background_color.as_deref(),
                    bold: style.bold == Some(true),
                    italic: style.italic == Some(true),
                    underlined: style.underline == Some(true),
                })
                .unwrap_or_default(),
        }
    }

    /// What the style says about a token, or `None` if it does not name it.
    pub(super) fn defined_look(&self, token: &str) -> Option<Look<'a>> {
        let mut look = self.own_look(token);
        match self.tokens {
            TokenLooks::BuiltIn(name) => {
                let style = css::style_named(name);
                if style.repeats_text_color && look.color == style.text {
                    look.color = None;
                }
                (look != Look::default() || style.has_plain_token(token)).then_some(look)
            }
            TokenLooks::Theme(styles) => styles
                .iter()
                .any(|(name, _)| css::theme_token(name).1 == token)
                .then_some(look),
        }
    }

    /// The look of a token, with the colors of all text where it has none.
    pub(crate) fn look(&self, token: &str) -> Look<'a> {
        let own = self.own_look(token);
        Look {
            color: own.color.or(self.text),
            background: own.background.or(self.background),
            ..own
        }
    }

    pub(crate) fn token_look(&self, kind: TokenKind) -> Look<'a> {
        self.look(kind.latex_macro().trim_end_matches("Tok"))
    }

    /// The look of code outside its tokens.
    pub(crate) fn block_look(&self) -> Look<'a> {
        Look {
            color: self.text,
            background: self.background,
            ..Look::default()
        }
    }

    pub(crate) fn line_number_look(&self) -> Look<'a> {
        Look {
            color: self.line_number.or(self.text),
            background: self.line_number_background.or(self.background),
            ..Look::default()
        }
    }
}

/// Settings of a terminal for a look: the closest of its sixteen colors, and
/// the weight, slant and line of the text.
pub(crate) fn terminal_settings(look: Look<'_>) -> String {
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
    use super::{Palette, terminal_settings};
    use crate::highlight::TokenKind;
    use crate::registry::SyntaxHighlighting;

    #[test]
    fn terminal_settings_match_pandoc() {
        for (style, kind, expected) in [
            ("pygments", TokenKind::Normal, "\x1b[0m\x1b[22;23;24m"),
            ("pygments", TokenKind::Keyword, "\x1b[32;1;23;24m"),
            ("tango", TokenKind::Number, "\x1b[94;107;22;23;24m"),
            ("zenburn", TokenKind::Operator, "\x1b[97;40;22;23;24m"),
            ("monochrome", TokenKind::Comment, "\x1b[0m\x1b[22;3;24m"),
        ] {
            let highlighting = SyntaxHighlighting::Style(style.into());
            let look = Palette::of(&highlighting).token_look(kind);
            assert_eq!(terminal_settings(look), expected, "{style}");
        }
    }
}
