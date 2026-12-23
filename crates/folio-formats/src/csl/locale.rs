//! CSL locales: terms, localized date forms and quotation marks.

use super::style::{
    DatePart, Element, Format, LocalizedDate, TermForm, date_parts, format, term_form,
    text_with_parts,
};
use crate::xml_tree::{self, Element as Xml};
use folio_core::model::ValidationLimits;
use hayagriva::citationberg;
use std::collections::{HashMap, HashSet};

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

/// The locales that apply to a document, most specific first.
#[derive(Clone, Debug, Default)]
pub(super) struct Locales {
    pub(super) language: String,
    chain: Vec<Locale>,
    /// Where the locales of the style end in the chain.
    archived: usize,
    /// Where the English terms that fill gaps start in the chain.
    fallback: usize,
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

/// The dialect that stands for a language given without a region.
fn primary_dialect(language: &str) -> Option<&'static str> {
    Some(match language {
        "af" => "af-ZA",
        "bg" => "bg-BG",
        "ca" => "ca-AD",
        "cs" => "cs-CZ",
        "da" => "da-DK",
        "de" => "de-DE",
        "el" => "el-GR",
        "en" => "en-US",
        "es" => "es-ES",
        "et" => "et-EE",
        "fa" => "fa-IR",
        "fi" => "fi-FI",
        "fr" => "fr-FR",
        "he" => "he-IL",
        "hr" => "hr-HR",
        "hu" => "hu-HU",
        "is" => "is-IS",
        "it" => "it-IT",
        "ja" => "ja-JP",
        "km" => "km-KH",
        "ko" => "ko-KR",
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
        "sr" => "sr-RS",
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
    language.split('-').next().unwrap_or(language)
}

/// The archived locale as XML, so that it is read like a style's own locale.
fn archived(locale: &citationberg::Locale) -> Result<Locale, String> {
    let file = citationberg::LocaleFile {
        version: "1.0".into(),
        lang: locale
            .lang
            .clone()
            .unwrap_or_else(|| citationberg::LocaleCode("en-US".into())),
        info: None,
        terms: locale.terms.clone(),
        date: locale.date.clone(),
        style_options: locale.style_options,
    };
    let source = file.to_xml().map_err(|error| error.to_string())?;
    let content = xml_tree::parse(&source, ValidationLimits::default())?;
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
        let available = hayagriva::archive::locales();
        let mut files: Vec<&str> = vec![language];
        files.extend(primary_dialect(base));
        files.push("en-US");
        let mut loaded: Vec<&str> = Vec::new();
        let mut fallback = None;
        for file in files {
            if file == "en-US" && !loaded.is_empty() {
                fallback.get_or_insert(chain.len());
            }
            if loaded.iter().any(|name| name.eq_ignore_ascii_case(file)) {
                continue;
            }
            let locale = available.iter().find(|locale| {
                locale
                    .lang
                    .as_ref()
                    .is_some_and(|code| code.0.eq_ignore_ascii_case(file))
            });
            if let Some(locale) = locale {
                chain.push(archived(locale)?);
                loaded.push(file);
            }
        }
        // An unknown language gets everything from English.
        let known = own > 0 || loaded.iter().any(|file| *file != "en-US");
        let language = if known { language } else { "en-US" };
        Ok(Self {
            language: language.to_owned(),
            archived: own,
            fallback: fallback.unwrap_or(chain.len()),
            chain,
        })
    }

    pub(super) fn is_english(&self) -> bool {
        base(&self.language).eq_ignore_ascii_case("en")
    }

    /// A term in the wanted form or the form that CSL falls back to.
    pub(super) fn term(&self, name: &str, form: TermForm) -> Option<&Term> {
        self.term_after(0, name, form)
    }

    /// Find a term from a place in the chain on. Every form in the wanted
    /// language comes before the English terms.
    fn term_after(&self, start: usize, name: &str, form: TermForm) -> Option<&Term> {
        let fallback = self.fallback.max(start);
        Self::find_term(&self.chain[start..fallback], name, form)
            .or_else(|| Self::find_term(&self.chain[fallback..], name, form))
    }

    fn find_term<'a>(chain: &'a [Locale], name: &str, form: TermForm) -> Option<&'a Term> {
        let mut form = form;
        loop {
            let key = (name.to_owned(), form);
            if let Some(term) = chain
                .iter()
                .find_map(|locale| locale.terms.get(&key).and_then(|terms| terms.first()))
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

    pub(super) fn ordinal_suffix(&self, number: i64, gender: Option<Gender>) -> &str {
        let find = |name: &str, accepted: &dyn Fn(&Term) -> bool| {
            let key = (name.to_owned(), TermForm::Long);
            // A locale that has ordinals of its own replaces all inherited ones.
            let locale = self.chain.iter().find(|locale| {
                locale
                    .terms
                    .contains_key(&("ordinal".into(), TermForm::Long))
            })?;
            let terms = locale.terms.get(&key)?;
            [gender, None].iter().find_map(|gender| {
                terms
                    .iter()
                    .find(|term| term.gender_form == *gender && accepted(term))
            })
        };
        let whole = (number < 100).then(|| {
            find(&format!("ordinal-{number:02}"), &|term| {
                matches!(term.ordinal_match, Some(OrdinalMatch::WholeNumber) | None)
            })
        });
        let two = find(&format!("ordinal-{:02}", number % 100), &|term| {
            number % 100 >= 10 && term.ordinal_match != Some(OrdinalMatch::WholeNumber)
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
            .or_else(|| find("ordinal", &|_| true))
            .map_or("", |term| term.single.as_str())
    }

    pub(super) fn long_ordinal(&self, number: i64) -> Option<&str> {
        self.text(&format!("long-ordinal-{number:02}"), TermForm::Long, false)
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
    pub(super) fn locator_words(&self) -> Vec<(String, &'static str)> {
        let mut words = Vec::new();
        for label in super::locator::LABELS {
            for form in [TermForm::Long, TermForm::Short, TermForm::Symbol] {
                if let Some(term) =
                    Self::find_term(&self.chain[self.archived..self.fallback], label, form)
                {
                    for word in [&term.single, &term.multiple] {
                        words.push((word.to_lowercase(), *label));
                    }
                }
            }
        }
        words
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
