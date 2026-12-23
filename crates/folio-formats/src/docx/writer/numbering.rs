//! The numbering part: one instance per list, one definition per marker kind.
use folio_core::model::{ListAttributes, ListNumberDelimiter, ListNumberStyle};

const LEVELS: usize = 9;
/// Instance used by paragraphs that belong to no numbered item.
const FIRST_NUMBER: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Marker {
    None,
    Bullet,
    /// A box that is ticked or empty.
    Task(bool),
    Number(ListAttributes),
}

impl Marker {
    /// Number of the abstract definition, spelled from what it looks like.
    fn definition(self) -> String {
        match self {
            Self::None => "990".to_owned(),
            Self::Bullet => "991".to_owned(),
            Self::Task(false) => "992".to_owned(),
            Self::Task(true) => "993".to_owned(),
            Self::Number(attributes) => {
                let style = match attributes.style {
                    ListNumberStyle::DefaultStyle => 2,
                    ListNumberStyle::Example => 3,
                    ListNumberStyle::Decimal => 4,
                    ListNumberStyle::LowerRoman => 5,
                    ListNumberStyle::UpperRoman => 6,
                    ListNumberStyle::LowerAlpha => 7,
                    ListNumberStyle::UpperAlpha => 8,
                };
                let delimiter = match attributes.delimiter {
                    ListNumberDelimiter::DefaultDelim => 0,
                    ListNumberDelimiter::Period => 1,
                    ListNumberDelimiter::OneParen => 2,
                    ListNumberDelimiter::TwoParens => 3,
                };
                format!("99{style}{delimiter}{}", attributes.start)
            }
        }
    }

    fn level(self, level: usize) -> String {
        const BULLETS: [(&str, &str); 3] = [
            ("\u{f0b7}", "Symbol"),
            ("o", "Courier New"),
            ("\u{f0a7}", "Wingdings"),
        ];
        let mut start = String::new();
        let mut run = String::new();
        let (format, text) = match self {
            Self::None => ("bullet", " ".to_owned()),
            Self::Bullet => {
                let (text, font) = BULLETS[level % BULLETS.len()];
                run = format!(
                    "<w:rPr><w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\" w:cs=\"{font}\" w:hint=\"default\" /></w:rPr>"
                );
                ("bullet", text.to_owned())
            }
            Self::Task(is_done) => ("bullet", if is_done { "☒" } else { "☐" }.to_owned()),
            Self::Number(attributes) => {
                start = format!("<w:start w:val=\"{}\" />", attributes.start);
                const DEFAULT_FORMATS: [&str; 3] = ["decimal", "lowerLetter", "lowerRoman"];
                let format = match attributes.style {
                    ListNumberStyle::DefaultStyle => DEFAULT_FORMATS[level % 3],
                    ListNumberStyle::Example | ListNumberStyle::Decimal => "decimal",
                    ListNumberStyle::LowerRoman => "lowerRoman",
                    ListNumberStyle::UpperRoman => "upperRoman",
                    ListNumberStyle::LowerAlpha => "lowerLetter",
                    ListNumberStyle::UpperAlpha => "upperLetter",
                };
                let number = level + 1;
                let text = match attributes.delimiter {
                    ListNumberDelimiter::OneParen => format!("%{number})"),
                    ListNumberDelimiter::TwoParens => format!("(%{number})"),
                    ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period => {
                        format!("%{number}.")
                    }
                };
                (format, text)
            }
        };
        format!(
            "<w:lvl w:ilvl=\"{level}\">{start}<w:numFmt w:val=\"{format}\" /><w:lvlText w:val=\"{text}\" /><w:lvlJc w:val=\"left\" /><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\" /></w:pPr>{run}</w:lvl>",
            720 * (level + 1)
        )
    }

    fn abstract_definition(self) -> String {
        let definition = self.definition();
        let levels = (0..LEVELS)
            .map(|level| self.level(level))
            .collect::<String>();
        format!(
            "<w:abstractNum w:abstractNumId=\"{definition}\"><w:nsid w:val=\"{:0>8}\" /><w:multiLevelType w:val=\"multilevel\" />{levels}</w:abstractNum>",
            format!("A{definition}")
        )
    }

    fn instance(self, number: usize) -> String {
        let restarts = match self {
            Self::Number(attributes) => (0..LEVELS)
                .map(|level| {
                    format!(
                        "<w:lvlOverride w:ilvl=\"{level}\"><w:startOverride w:val=\"{}\" /></w:lvlOverride>",
                        attributes.start
                    )
                })
                .collect(),
            Self::None | Self::Bullet | Self::Task(_) => String::new(),
        };
        format!(
            "<w:num w:numId=\"{number}\"><w:abstractNumId w:val=\"{}\" />{restarts}</w:num>",
            self.definition()
        )
    }
}

#[derive(Debug)]
pub(super) struct NumberedLists(Vec<Marker>);

impl Default for NumberedLists {
    fn default() -> Self {
        Self(vec![Marker::None])
    }
}

impl NumberedLists {
    /// Open a list and return the number its items refer to. Example lists
    /// all continue the first one.
    pub(super) fn start(&mut self, marker: Marker) -> usize {
        let is_example = |marker: &Marker| {
            matches!(marker, Marker::Number(attributes)
                if attributes.style == ListNumberStyle::Example)
        };
        if is_example(&marker)
            && let Some(first) = self.0.iter().position(is_example)
        {
            return FIRST_NUMBER + first;
        }
        self.0.push(marker);
        FIRST_NUMBER + self.0.len() - 1
    }

    /// Abstract definitions, each once, and the instances that use them.
    pub(super) fn to_xml(&self) -> (String, String) {
        let mut seen = std::collections::HashSet::new();
        let definitions = self
            .0
            .iter()
            .filter(|marker| seen.insert(marker.definition()))
            .map(|marker| marker.abstract_definition())
            .collect();
        let instances = self
            .0
            .iter()
            .enumerate()
            .map(|(index, marker)| marker.instance(FIRST_NUMBER + index))
            .collect();
        (definitions, instances)
    }
}
