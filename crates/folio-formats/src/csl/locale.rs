//! CSL locales: terms, localized date forms and quotation marks.

use super::style::{
    DatePart, Element, Format, LocalizedDate, TermForm, date_parts, format, term_form,
    text_with_parts,
};
use crate::xml_tree::{self, Element as Xml};
use folio_core::model::ValidationLimits;
use std::collections::{HashMap, HashSet};

macro_rules! bundled_locales {
    ($($language:literal)*) => {
        &[$((
            $language,
            include_str!(concat!("../../data/csl/locales/locales-", $language, ".xml")),
        )),*]
    };
}

/// The unmodified locale files of the CSL project, parsed only when a document
/// needs them. See `LICENSES.md`.
const BUNDLED: &[(&str, &str)] = bundled_locales!(
    "af-ZA" "ar" "bal-PK" "bg-BG" "brh-PK" "ca-AD" "cs-CZ" "cy-GB" "da-DK" "de-AT" "de-CH"
    "de-DE" "el-GR" "en-GB" "en-US" "es-CL" "es-ES" "es-MX" "et-EE" "eu" "fa-IR" "fi-FI"
    "fr-CA" "fr-FR" "gl-ES" "he-IL" "hi-IN" "hr-HR" "hu-HU" "hy-AM" "id-ID" "is-IS" "it-IT"
    "ja-JP" "km-KH" "ko-KR" "la" "lij-IT" "lt-LT" "lv-LV" "mn-MN" "ms-MY" "nb-NO" "nl-NL"
    "nn-NO" "pa-PK" "pl-PL" "pt-BR" "pt-PT" "ro-RO" "ru-RU" "sk-SK" "sl-SI" "sr-Cyrl-RS"
    "sr-Latn-RS" "sv-SE" "th-TH" "tl-PH" "tr-TR" "uk-UA" "vi-VN" "zh-CN" "zh-TW"
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Gender {
    Masculine,
    Feminine,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OrdinalMatch {
    LastDigit,
    LastTwoDigits,
    WholeNumber,
}

#[derive(Clone, Debug)]
pub(super) struct Term {
    pub(super) single: String,
    pub(super) multiple: String,
    gender: Option<Gender>,
    gender_form: Option<Gender>,
    ordinal_match: Option<OrdinalMatch>,
}

impl Term {
    /// Whether the term may stand with a noun of a gender. Anything may stand
    /// with a noun that has none.
    fn agrees(&self, gender: Option<Gender>) -> bool {
        gender.is_none() || self.gender_form.is_none_or(|own| Some(own) == gender)
    }
}

#[derive(Clone, Debug)]
pub(super) struct DateForm {
    pub(super) form: LocalizedDate,
    pub(super) format: Format,
    pub(super) parts: Vec<DatePart>,
    /// Bytes in its attributes and those of its parts.
    pub(super) text: usize,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Locale {
    language: Option<String>,
    terms: HashMap<(String, TermForm), Vec<Term>>,
    dates: Vec<DateForm>,
    limit_ordinals_to_day_one: Option<bool>,
    punctuation_in_quote: Option<bool>,
}

/// The locales that apply to a document, most specific first: those of the
/// style, then one bundled file. As in Pandoc, a term that the file lacks is not
/// taken from another one.
#[derive(Clone, Debug, Default)]
pub(super) struct Locales {
    pub(super) language: String,
    chain: Vec<Locale>,
    /// English words accepted as locator aliases, not rendered as terms.
    english: Locale,
    /// Where the locales of the style end in the chain.
    styled: usize,
}

pub(super) fn read(source: &Xml) -> Result<Locale, String> {
    let mut locale = Locale {
        language: source.attribute("lang").map(str::to_owned),
        ..Locale::default()
    };
    for child in source.elements() {
        match child.name.as_str() {
            "terms" => {
                for term in child.named("term") {
                    let text = |name: &str| {
                        term.child(name)
                            .map_or_else(|| term.own_text(), |child| child.own_text())
                    };
                    let gender = |name: &str| match term.value(name) {
                        "masculine" => Some(Gender::Masculine),
                        "feminine" => Some(Gender::Feminine),
                        _ => None,
                    };
                    let key = (term.value("name").to_owned(), term_form(term.value("form")));
                    locale.terms.entry(key).or_default().push(Term {
                        single: text("single"),
                        multiple: text("multiple"),
                        gender: gender("gender"),
                        gender_form: gender("gender-form"),
                        ordinal_match: match term.value("match") {
                            "last-digit" => Some(OrdinalMatch::LastDigit),
                            "last-two-digits" => Some(OrdinalMatch::LastTwoDigits),
                            "whole-number" => Some(OrdinalMatch::WholeNumber),
                            _ => None,
                        },
                    });
                }
            }
            "date" => locale.dates.push(DateForm {
                form: match child.value("form") {
                    "numeric" => LocalizedDate::Numeric,
                    _ => LocalizedDate::Text,
                },
                format: format(child),
                parts: date_parts(child),
                text: text_with_parts(child),
            }),
            "style-options" => {
                let option = |name: &str| child.attribute(name).map(|value| value == "true");
                locale.limit_ordinals_to_day_one = option("limit-day-ordinals-to-day-1");
                locale.punctuation_in_quote = option("punctuation-in-quote");
            }
            _ => {}
        }
    }
    Ok(locale)
}

/// The dialect that stands for a language given without a region. Languages
/// that Pandoc leaves in English when they have no region are not listed.
fn primary_dialect(language: &str) -> Option<&'static str> {
    Some(match language {
        "af" => "af-ZA",
        "bg" => "bg-BG",
        "ca" => "ca-AD",
        "cs" => "cs-CZ",
        "cy" => "cy-GB",
        "da" => "da-DK",
        "de" => "de-DE",
        "el" => "el-GR",
        "en" => "en-US",
        "es" => "es-ES",
        "et" => "et-EE",
        "eu" => "eu",
        "fa" => "fa-IR",
        "fi" => "fi-FI",
        "fr" => "fr-FR",
        "he" => "he-IL",
        "hr" => "hr-HR",
        "hu" => "hu-HU",
        "id" => "id-ID",
        "is" => "is-IS",
        "it" => "it-IT",
        "ja" => "ja-JP",
        "km" => "km-KH",
        "ko" => "ko-KR",
        "la" => "la",
        "lt" => "lt-LT",
        "lv" => "lv-LV",
        "mn" => "mn-MN",
        "nb" => "nb-NO",
        "nl" => "nl-NL",
        "nn" => "nn-NO",
        "pl" => "pl-PL",
        "pt" => "pt-PT",
        "ro" => "ro-RO",
        "ru" => "ru-RU",
        "sk" => "sk-SK",
        "sl" => "sl-SI",
        "sr" => "sr-Cyrl-RS",
        "sv" => "sv-SE",
        "th" => "th-TH",
        "tr" => "tr-TR",
        "uk" => "uk-UA",
        "vi" => "vi-VN",
        "zh" => "zh-CN",
        _ => return None,
    })
}

fn base(language: &str) -> &str {
    language.split(['-', '_']).next().unwrap_or(language)
}

/// The language and region of a tag. As Pandoc does, the choice of a file
/// ignores scripts, variants and extensions.
fn language_and_region(tag: &str) -> String {
    let mut subtags = tag.split(['-', '_']);
    let language = subtags.next().unwrap_or(tag);
    let region = subtags
        .take_while(|subtag| subtag.len() > 1)
        .find(|subtag| subtag.len() == 2 || subtag.bytes().all(|byte| byte.is_ascii_digit()));
    match region {
        Some(region) => format!("{language}-{region}"),
        None => language.to_owned(),
    }
}

fn bundled(source: &str) -> Result<Locale, String> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let content = xml_tree::parse(source, ValidationLimits::default())?;
    let root = super::style::root_element(&content).ok_or("empty locale")?;
    let mut locale = read(root)?;
    // Styles write these names either way.
    for (one, other) in [
        ("and-others", "and others"),
        ("sub-verbo", "sub verbo"),
        ("sub verbo", "sub-verbo"),
    ] {
        for form in [TermForm::Long, TermForm::Short, TermForm::Symbol] {
            if let Some(terms) = locale.terms.get(&(one.to_owned(), form)).cloned() {
                locale
                    .terms
                    .entry((other.to_owned(), form))
                    .or_insert(terms);
            }
        }
    }
    Ok(locale)
}

impl Locales {
    pub(super) fn select(style: &[Locale], language: &str) -> Result<Self, String> {
        let same = |locale: &Locale, wanted: Option<&str>| match (&locale.language, wanted) {
            (Some(own), Some(wanted)) => own.eq_ignore_ascii_case(wanted),
            (None, None) => true,
            _ => false,
        };
        let base = base(language);
        let mut wanted = vec![Some(language)];
        if base != language {
            wanted.push(Some(base));
        }
        wanted.push(None);
        let mut chain = Vec::new();
        for wanted in wanted {
            chain.extend(style.iter().filter(|locale| same(locale, wanted)).cloned());
        }
        let own = chain.len();
        let exact = language_and_region(language);
        let mut files: Vec<&str> = vec![&exact];
        files.extend(primary_dialect(&base.to_ascii_lowercase()));
        files.push("en-US");
        let (file, source) = files
            .iter()
            .find_map(|wanted| {
                BUNDLED
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            })
            .ok_or("the English locale is missing")?;
        let locale = bundled(source)?;
        let english = if file.eq_ignore_ascii_case(&"en-US") {
            locale.clone()
        } else {
            let source = BUNDLED
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("en-US"))
                .map(|(_, source)| *source)
                .ok_or("the English locale is missing")?;
            bundled(source)?
        };
        chain.push(locale);
        // An unknown language gets everything from English.
        let known = own > 0 || *file != "en-US";
        let language = if known { language } else { "en-US" };
        Ok(Self {
            language: language.to_owned(),
            styled: own,
            chain,
            english,
        })
    }

    pub(super) fn is_english(&self) -> bool {
        base(&self.language).eq_ignore_ascii_case("en")
    }

    /// A term in the wanted form or the form that CSL falls back to.
    pub(super) fn term(&self, name: &str, form: TermForm) -> Option<&Term> {
        Self::find_term(&self.chain, name, form)
    }

    fn find_term<'a>(chain: &'a [Locale], name: &str, form: TermForm) -> Option<&'a Term> {
        let mut form = form;
        loop {
            let key = (name.to_owned(), form);
            if let Some(term) = chain
                .iter()
                .find_map(|locale| locale.terms.get(&key).and_then(|terms| terms.last()))
            {
                return Some(term);
            }
            form = match form {
                TermForm::Symbol => TermForm::Short,
                TermForm::VerbShort => TermForm::Verb,
                TermForm::Verb | TermForm::Short => TermForm::Long,
                TermForm::Long => return None,
            };
        }
    }

    pub(super) fn text(&self, name: &str, form: TermForm, plural: bool) -> Option<&str> {
        self.term(name, form).map(|term| {
            if plural {
                term.multiple.as_str()
            } else {
                term.single.as_str()
            }
        })
    }

    pub(super) fn gender(&self, name: &str) -> Option<Gender> {
        self.term(name, TermForm::Long)?.gender
    }

    /// The last definition of a long term that is accepted.
    fn last_accepted(&self, name: &str, accepted: impl Fn(&Term) -> bool) -> Option<&Term> {
        let key = (name.to_owned(), TermForm::Long);
        let terms = self
            .chain
            .iter()
            .find_map(|locale| locale.terms.get(&key))?;
        terms.iter().rev().find(|term| accepted(term))
    }

    /// The suffix of an ordinal number, chosen as Pandoc does: term by term
    /// through the chain, and the general `ordinal` term without regard to
    /// gender.
    pub(super) fn ordinal_suffix(&self, number: i64, gender: Option<Gender>) -> &str {
        let find = |name: &str, accepted: &dyn Fn(&Term) -> bool| {
            self.last_accepted(name, |term| term.agrees(gender) && accepted(term))
        };
        let whole = (number < 100).then(|| {
            find(&format!("ordinal-{number:02}"), &|term| {
                matches!(term.ordinal_match, Some(OrdinalMatch::WholeNumber) | None)
            })
        });
        let two = find(&format!("ordinal-{:02}", number % 100), &|term| {
            // `ordinal-00` to `ordinal-09` stand for two digits only if they say so.
            match term.ordinal_match {
                Some(OrdinalMatch::LastTwoDigits) => true,
                Some(OrdinalMatch::WholeNumber) => false,
                _ => number % 100 >= 10,
            }
        });
        let one = find(&format!("ordinal-{:02}", number % 10), &|term| {
            !matches!(
                term.ordinal_match,
                Some(OrdinalMatch::WholeNumber | OrdinalMatch::LastTwoDigits)
            )
        });
        whole
            .flatten()
            .or(two)
            .or(one)
            .or_else(|| self.last_accepted("ordinal", |_| true))
            .map_or("", |term| term.single.as_str())
    }

    pub(super) fn long_ordinal(&self, number: i64, gender: Option<Gender>) -> Option<&str> {
        self.last_accepted(&format!("long-ordinal-{number:02}"), |term| {
            term.agrees(gender)
        })
        .map(|term| term.single.as_str())
    }

    pub(super) fn date(&self, form: LocalizedDate) -> Option<&DateForm> {
        self.chain
            .iter()
            .find_map(|locale| locale.dates.iter().find(|date| date.form == form))
    }

    pub(super) fn punctuation_in_quote(&self) -> bool {
        self.chain
            .iter()
            .find_map(|locale| locale.punctuation_in_quote)
            .unwrap_or(false)
    }

    pub(super) fn limit_ordinals_to_day_one(&self) -> bool {
        self.chain
            .iter()
            .find_map(|locale| locale.limit_ordinals_to_day_one)
            .unwrap_or(false)
    }

    /// Opening and closing marks of outer and inner quotations.
    pub(super) fn quotes(&self) -> [&str; 4] {
        let mark = |name: &str, default: &'static str| {
            self.text(name, TermForm::Long, false).unwrap_or(default)
        };
        [
            mark("open-quote", "“"),
            mark("close-quote", "”"),
            mark("open-inner-quote", "‘"),
            mark("close-inner-quote", "’"),
        ]
    }

    /// Locator labels with the words that name them, for reading locators. The
    /// terms of the style do not count.
    pub(super) fn is_afrikaans(&self) -> bool {
        base(&self.language).eq_ignore_ascii_case("af")
    }

    pub(super) fn locator_words(&self) -> Vec<(String, &'static str)> {
        let mut words = Vec::new();
        for label in super::locator::LABELS {
            for form in [TermForm::Long, TermForm::Short, TermForm::Symbol] {
                if let Some(term) = Self::find_term(&self.chain[self.styled..], label, form) {
                    for word in [&term.single, &term.multiple] {
                        if !word.is_empty() {
                            words.push((word.to_lowercase(), *label));
                        }
                    }
                }
            }
        }
        if self.is_afrikaans() {
            for form in [TermForm::Long, TermForm::Short, TermForm::Symbol] {
                let key = ("page".to_owned(), form);
                if let Some(term) = self.english.terms.get(&key).and_then(|terms| terms.last()) {
                    if !term.single.is_empty() {
                        words.push((term.single.to_lowercase(), "page"));
                    }
                    if form != TermForm::Long && !term.multiple.is_empty() {
                        words.push((term.multiple.to_lowercase(), "page"));
                    }
                }
            }
        }
        words
    }
}

#[cfg(test)]
mod tests {
    use super::{Locales, TermForm};

    #[test]
    fn locator_aliases_include_english_without_changing_locale_output() {
        let locales = Locales::select(&[], "af").unwrap();
        let words = locales.locator_words();
        assert!(words.contains(&("p.".to_owned(), "page")));
        assert!(words.contains(&("pp.".to_owned(), "page")));
        assert!(words.contains(&("page".to_owned(), "page")));
        assert!(!words.contains(&("pages".to_owned(), "page")));
        assert_eq!(locales.text("page", TermForm::Short, false), Some("bl."));
    }
}

/// True when an element tree renders the variable anywhere.
pub(super) fn mentions(
    elements: &[Element],
    macros: &HashMap<String, Vec<Element>>,
    variable: &str,
) -> bool {
    use super::style::Kind;
    let mut seen: HashSet<&str> = HashSet::new();
    let mut pending: Vec<&Element> = elements.iter().collect();
    while let Some(element) = pending.pop() {
        match &element.kind {
            Kind::Variable { name, .. } if name == variable => return true,
            Kind::Number { variable: name, .. } if name == variable => return true,
            Kind::Macro(name) if seen.insert(name) => {
                pending.extend(macros.get(name).into_iter().flatten());
            }
            Kind::Group(children) => pending.extend(children),
            Kind::Choose(branches) => {
                pending.extend(branches.iter().flat_map(|branch| &branch.children));
            }
            Kind::Names(names) => pending.extend(names.substitute.iter()),
            _ => {}
        }
    }
    false
}
