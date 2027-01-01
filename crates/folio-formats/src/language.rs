//! Tags of languages, as far as Pandoc reads them.

/// A language tag of BCP 47.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Language {
    /// The tag as Pandoc writes it, without what it cannot read at the end.
    pub(crate) tag: String,
    /// The language with its extensions, such as `zh-yue`.
    pub(crate) code: String,
    pub(crate) script: Option<String>,
    pub(crate) country: Option<String>,
    /// Such as `1901`, in lower case.
    pub(crate) variants: Vec<String>,
}

impl Language {
    pub(crate) fn parse(tag: &str) -> Option<Self> {
        let tag = tag.split(char::is_whitespace).next()?;
        let is_alphabetic = |part: &str| part.bytes().all(|byte| byte.is_ascii_alphabetic());
        let is_alphanumeric = |part: &str| part.bytes().all(|byte| byte.is_ascii_alphanumeric());
        let mut parts = tag.split(['-', '_']).peekable();
        let primary = parts.next()?;
        if !(2..=8).contains(&primary.len()) || !is_alphabetic(primary) {
            return None;
        }
        let mut code = primary.to_ascii_lowercase();
        if primary.len() <= 3 {
            for _ in 0..3 {
                let Some(part) = parts.next_if(|part| part.len() == 3 && is_alphabetic(part))
                else {
                    break;
                };
                code = format!("{code}-{}", part.to_ascii_lowercase());
            }
        }
        let mut tag = code.clone();
        let script = parts
            .next_if(|part| part.len() == 4 && is_alphabetic(part))
            .map(|part| part[..1].to_ascii_uppercase() + &part[1..].to_ascii_lowercase());
        if let Some(script) = &script {
            tag = format!("{tag}-{script}");
        }
        let country = parts
            .next_if(|part| {
                part.len() == 2 && is_alphabetic(part)
                    || part.len() == 3 && part.bytes().all(|byte| byte.is_ascii_digit())
            })
            .map(str::to_ascii_uppercase);
        if let Some(country) = &country {
            tag = format!("{tag}-{country}");
        }
        let mut variants = Vec::new();
        while let Some(variant) = parts.next_if(|part| {
            let is_year = part.len() == 4 && part.starts_with(|ch: char| ch.is_ascii_digit());
            (is_year || (5..=8).contains(&part.len())) && is_alphanumeric(part)
        }) {
            let variant = variant.to_ascii_lowercase();
            tag = format!("{tag}-{variant}");
            variants.push(variant);
        }
        // Extensions and private parts, each after a single character, which
        // is in lower case wherever it stands.
        if let Some(single) = parts.next_if(|part| part.len() == 1 && is_alphanumeric(part)) {
            tag = format!("{tag}-{}", single.to_ascii_lowercase());
            while let Some(part) =
                parts.next_if(|part| (1..=8).contains(&part.len()) && is_alphanumeric(part))
            {
                tag = match part.len() {
                    1 => format!("{tag}-{}", part.to_ascii_lowercase()),
                    _ => format!("{tag}-{part}"),
                };
            }
        }
        Some(Self {
            tag,
            code,
            script,
            country,
            variants,
        })
    }

    /// Whether this is its script, country or one of its variants.
    pub(crate) fn has(&self, part: &str) -> bool {
        self.script.as_deref() == Some(part)
            || self.country.as_deref() == Some(part)
            || self.variants.iter().any(|variant| variant == part)
    }

    /// Whether office programs take it for one of their languages with complex
    /// scripts, which are written from right to left.
    pub(crate) fn is_right_to_left(&self) -> bool {
        RIGHT_TO_LEFT.contains(&self.code.as_str())
    }
}

const RIGHT_TO_LEFT: &[&str] = &["ar", "ckb", "dv", "fa", "he", "sd", "ur", "yi"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags_are_read_as_far_as_they_are_valid() {
        for (given, tag, code, country) in [
            ("de", "de", "de", None),
            ("zh_HANT_tw", "zh-Hant-TW", "zh", Some("TW")),
            ("zh-YUE-hk", "zh-yue-HK", "zh-yue", Some("HK")),
            ("de-1901-AT", "de-1901", "de", None),
            ("de-AT-x-CH-D", "de-AT-x-CH-d", "de", Some("AT")),
            ("de-x-CH", "de-x-CH", "de", None),
            ("es-419", "es-419", "es", Some("419")),
            ("de-AT!", "de", "de", None),
            ("de-é", "de", "de", None),
            ("de-AT foo", "de-AT", "de", Some("AT")),
        ] {
            let language = Language::parse(given).unwrap();
            assert_eq!(language.tag, tag, "{given}");
            assert_eq!(language.code, code, "{given}");
            assert_eq!(language.country.as_deref(), country, "{given}");
        }
        for given in ["", "a-b", "de!", " de", "i-klingon", "abcdefghi"] {
            assert_eq!(Language::parse(given), None, "{given}");
        }
    }
}
