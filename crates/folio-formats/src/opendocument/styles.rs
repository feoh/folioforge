//! Named, default and list styles consulted while reading OpenDocument text.
use super::xml::{Node, Ns};
use folio_core::model::{ListAttributes, ListNumberDelimiter, ListNumberStyle};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum VerticalPosition {
    #[default]
    Normal,
    Super,
    Sub,
}

/// Mode of an underline or strike-through line, when one is drawn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum LineMode {
    Continuous,
    SkipWhiteSpace,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct TextProps {
    pub italic: bool,
    pub bold: bool,
    pub position: VerticalPosition,
    pub underline: Option<LineMode>,
    pub strike: Option<LineMode>,
}

impl TextProps {
    fn read(node: &Node) -> Self {
        let line = |kind: &str| {
            let drawn = node
                .attr(Ns::Style, &format!("text-{kind}-style"))
                .is_some_and(|value| value != "none");
            drawn.then(
                || match node.attr(Ns::Style, &format!("text-{kind}-mode")) {
                    Some("skip-white-space") => LineMode::SkipWhiteSpace,
                    _ => LineMode::Continuous,
                },
            )
        };
        let position = node
            .attr(Ns::Style, "text-position")
            .and_then(|value| value.split_whitespace().next())
            .map_or(VerticalPosition::Normal, |value| match value {
                "super" => VerticalPosition::Super,
                "sub" => VerticalPosition::Sub,
                percent => match percent
                    .strip_suffix('%')
                    .filter(|number| !number.starts_with('+'))
                    .and_then(|number| number.parse::<f64>().ok())
                {
                    Some(number) if number > 0.0 => VerticalPosition::Super,
                    Some(number) if number < 0.0 => VerticalPosition::Sub,
                    _ => VerticalPosition::Normal,
                },
            });
        Self {
            italic: matches!(node.attr(Ns::Fo, "font-style"), Some("italic" | "oblique")),
            bold: matches!(
                node.attr(Ns::Fo, "font-weight"),
                Some("bold" | "700" | "800" | "900")
            ),
            position,
            underline: line("underline"),
            strike: line("line-through"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Style {
    family: Option<String>,
    parent: Option<String>,
    pub text: Option<TextProps>,
    /// Whether `fo:margin-left` indents far enough to read as a quotation.
    quote_margin: Option<bool>,
    /// Whether the style only stands for formatting without a name.
    automatic: bool,
}

/// Properties a style is compared with when no enclosing style applies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Baseline {
    Known(TextProps),
    /// The family has a default style that says nothing about text.
    Unspecified,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum ListLevel {
    Bullet,
    Number(ListAttributes),
}

#[derive(Clone, Debug, Default)]
pub(super) struct Styles {
    named: HashMap<String, Style>,
    defaults: HashMap<String, Option<TextProps>>,
    lists: HashMap<String, BTreeMap<usize, ListLevel>>,
}

/// Length in whole points-of-a-millimetre terms: `5.4mm` stays, `5.5mm` quotes.
fn is_quote_margin(value: &str) -> bool {
    let split = value
        .find(|character: char| !(character.is_ascii_digit() || matches!(character, '.' | '-')))
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(split);
    if number.starts_with('.') {
        return false;
    }
    let Ok(number) = number.parse::<f64>() else {
        return false;
    };
    let measure = match unit {
        "%" | "mm" => number,
        "cm" => number * 10.0,
        "in" => number * 25.4,
        "pt" | "px" => number * 25.4 / 72.0,
        "pc" => number * 12.0 * 25.4 / 72.0,
        _ => return false,
    };
    measure.round_ties_even() > 5.0
}

fn list_level(node: &Node) -> Option<(usize, ListLevel)> {
    if node.ns != Ns::Text || !node.name.starts_with("list-level-style-") {
        return None;
    }
    let level = node.attr(Ns::Text, "level")?.parse().ok()?;
    let style = match node.attr(Ns::Style, "num-format") {
        Some("1") => ListNumberStyle::Decimal,
        Some("a") => ListNumberStyle::LowerAlpha,
        Some("A") => ListNumberStyle::UpperAlpha,
        Some("i") => ListNumberStyle::LowerRoman,
        Some("I") => ListNumberStyle::UpperRoman,
        _ => return Some((level, ListLevel::Bullet)),
    };
    if node.name != "list-level-style-number" {
        return Some((level, ListLevel::Bullet));
    }
    let affix = |name| node.attr(Ns::Style, name).unwrap_or_default();
    let delimiter = match (affix("num-prefix"), affix("num-suffix")) {
        ("(", ")") => ListNumberDelimiter::TwoParens,
        ("", ")") => ListNumberDelimiter::OneParen,
        ("", ".") => ListNumberDelimiter::Period,
        _ => ListNumberDelimiter::DefaultDelim,
    };
    let start = node
        .attr(Ns::Text, "start-value")
        .and_then(|value| value.parse().ok())
        .unwrap_or(1);
    Some((
        level,
        ListLevel::Number(ListAttributes {
            start,
            style,
            delimiter,
        }),
    ))
}

/// Style names spell characters that names in XML cannot have as `_20_`.
fn decode_name(name: &str) -> String {
    let mut decoded = String::with_capacity(name.len());
    let mut rest = name;
    while let Some((before, after)) = rest.split_once('_') {
        decoded.push_str(before);
        let character = after.split_once('_').and_then(|(code, rest)| {
            let character = u32::from_str_radix(code, 16)
                .ok()
                .and_then(char::from_u32)?;
            Some((character, rest))
        });
        if let Some((character, after)) = character {
            decoded.push(character);
            rest = after;
        } else {
            decoded.push('_');
            rest = after;
        }
    }
    decoded + rest
}

impl Styles {
    /// Add the styles below a document root, overriding earlier ones by name.
    /// Returns whether the root declares any style container.
    pub fn collect(&mut self, root: &Node) -> bool {
        let mut found = false;
        for container in root.elements() {
            if container.ns != Ns::Office
                || !matches!(container.name.as_str(), "styles" | "automatic-styles")
            {
                continue;
            }
            found = true;
            for node in container.elements() {
                self.add(node, container.name == "automatic-styles");
            }
        }
        found
    }

    fn add(&mut self, node: &Node, automatic: bool) {
        let text = node
            .child(Ns::Style, "text-properties")
            .map(TextProps::read);
        if node.is(Ns::Style, "default-style") {
            if let Some(family) = node.attr(Ns::Style, "family") {
                self.defaults.insert(family.to_owned(), text);
            }
            return;
        }
        let Some(name) = node.attr(Ns::Style, "name") else {
            return;
        };
        if node.is(Ns::Style, "style") {
            let attribute = |name| node.attr(Ns::Style, name).map(str::to_owned);
            let quote_margin = node
                .child(Ns::Style, "paragraph-properties")
                .and_then(|properties| properties.attr(Ns::Fo, "margin-left"))
                .map(is_quote_margin);
            self.named.insert(
                name.to_owned(),
                Style {
                    family: attribute("family"),
                    parent: attribute("parent-style-name"),
                    text,
                    quote_margin,
                    automatic,
                },
            );
        } else if node.is(Ns::Text, "list-style") {
            self.lists.insert(
                name.to_owned(),
                node.elements().filter_map(list_level).collect(),
            );
        }
    }

    pub fn get(&self, name: &str) -> Option<&Style> {
        self.named.get(name)
    }

    /// The named style followed by its ancestors, stopping at a cycle.
    fn chain<'a>(&'a self, name: &'a str) -> impl Iterator<Item = (&'a str, &'a Style)> {
        let mut seen = HashSet::new();
        let mut next = Some(name);
        std::iter::from_fn(move || {
            let name = next.take()?;
            let style = self.named.get(name)?;
            if !seen.insert(name) {
                return None;
            }
            next = style.parent.as_deref();
            Some((name, style))
        })
    }

    pub fn is_automatic(&self, name: &str) -> bool {
        self.get(name).is_some_and(|style| style.automatic)
    }

    /// The name that the author of a document sees for a style, or for the one
    /// that automatic formatting starts from.
    pub fn display_name(&self, name: &str) -> Option<String> {
        let named = if self.is_automatic(name) {
            let (_, last) = self
                .chain(name)
                .take_while(|(_, style)| style.automatic)
                .last()?;
            last.parent.as_deref()?
        } else {
            name
        };
        Some(decode_name(named))
    }

    pub fn is_preformatted(&self, name: &str) -> bool {
        const PREFORMATTED: &str = "Preformatted_20_Text";
        self.chain(name).any(|(name, style)| {
            name == PREFORMATTED || style.parent.as_deref() == Some(PREFORMATTED)
        })
    }

    pub fn is_quote(&self, name: &str) -> bool {
        self.chain(name)
            .find_map(|(_, style)| style.quote_margin)
            .unwrap_or(false)
    }

    pub fn baseline(&self, style: &Style) -> Baseline {
        match style
            .family
            .as_ref()
            .and_then(|family| self.defaults.get(family))
        {
            Some(Some(props)) => Baseline::Known(*props),
            Some(None) => Baseline::Unspecified,
            None => Baseline::Known(TextProps::default()),
        }
    }

    /// Marker for a list at `level`, falling back to the nearest shallower one.
    pub fn list_level(&self, name: Option<&str>, level: usize) -> ListLevel {
        name.and_then(|name| self.lists.get(name))
            .and_then(|levels| levels.range(..=level).next_back())
            .map_or(
                ListLevel::Number(ListAttributes {
                    start: 1,
                    style: ListNumberStyle::DefaultStyle,
                    delimiter: ListNumberDelimiter::DefaultDelim,
                }),
                |(_, level)| *level,
            )
    }
}
