//! Interpretation of one BibTeX or BibLaTeX entry as CSL reference metadata,
//! following the reference's field mapping.
//!
//! Field values are LaTeX. Titles are converted to sentence case when the
//! entry's language is English (the default). Names are split into given,
//! particle, family and suffix parts; dates come from EDTF `date`-style
//! fields or from `year`/`month`/`day`. The two profiles differ in how
//! publisher and place lists are joined and in whether `addendum` is read.

use super::Profile;
use super::latex::{self, Inlines, stringify};
use super::names::split_str_when;
use super::parse::Item;
use super::sentence_case::{mark_protected, sentence_case};
use crate::csl::date::{CslDate, edtf};
use folio_core::model::{Inline, MetaValue};
use std::collections::BTreeMap;

type Options = Vec<(String, String)>;

/// The reference metadata for `item`, or `None` for an `@xdata` entry.
pub(super) fn reference(item: &Item, profile: Profile) -> Option<BTreeMap<String, MetaValue>> {
    if item.entry_type == "xdata" {
        return None;
    }
    let mut entry = Entry {
        item,
        profile,
        sentence_case: true,
        variables: BTreeMap::new(),
    };
    entry.read();
    let mut map = entry.variables;
    map.insert("id".into(), MetaValue::String(item.id.clone()));
    Some(map)
}

struct Entry<'a> {
    item: &'a Item,
    profile: Profile,
    /// Whether titles are converted to sentence case.
    sentence_case: bool,
    variables: BTreeMap<String, MetaValue>,
}

fn non_empty(inlines: &[Inline]) -> bool {
    !inlines.is_empty()
}

/// Join non-empty parts with `sep` and a space, omitting the separator after
/// a part that already ends in punctuation.
fn concat_with(sep: char, parts: Vec<Vec<Inline>>) -> Vec<Inline> {
    let mut joined = Inlines::default();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        if joined.0.is_empty() {
            joined.append(part);
            continue;
        }
        let ends_in_punctuation = matches!(
            joined.0.last(),
            Some(Inline::Str(text)) if text.ends_with(['!', '?', '.', ',', ':', ';'])
        );
        if !ends_in_punctuation {
            joined.push(Inline::Str(sep.to_string()));
        }
        joined.push(Inline::Space);
        joined.append(part);
    }
    joined.0
}

/// Split inlines at `Space, Str "and", Space`.
fn split_by_and(inlines: Vec<Inline>) -> Vec<Vec<Inline>> {
    let mut parts = vec![Vec::new()];
    let mut index = 0;
    while index < inlines.len() {
        if inlines[index] == Inline::Space
            && inlines.get(index + 1) == Some(&Inline::Str("and".into()))
            && inlines.get(index + 2) == Some(&Inline::Space)
        {
            parts.push(Vec::new());
            index += 3;
        } else {
            parts
                .last_mut()
                .expect("parts start non-empty")
                .push(inlines[index].clone());
            index += 1;
        }
    }
    parts
}

/// Map BibLaTeX string keys (such as `inpress`) to English terms.
pub(super) fn resolve_key(key: &str) -> &str {
    match key {
        "inpress" => "in press",
        "forthcoming" => "forthcoming",
        "submitted" => "submitted",
        "inpreparation" => "in preparation",
        "prepublished" => "pre-published",
        "jourser" => "series",
        "newseries" => "new series",
        "oldseries" => "old series",
        "mathesis" => "Master’s thesis",
        "phdthesis" => "PhD thesis",
        "candthesis" => "Candidate thesis",
        "techreport" => "technical report",
        "resreport" => "research report",
        "software" => "computer software",
        "datacd" => "CD-ROM",
        "audiocd" => "audio CD",
        "patent" => "patent",
        "patentus" => "U.S. patent",
        other => other,
    }
}

fn resolve_keys(inlines: Vec<Inline>) -> Vec<Inline> {
    inlines
        .into_iter()
        .map(|inline| match inline {
            Inline::Str(text) => Inline::Str(resolve_key(&text).to_owned()),
            other => other,
        })
        .collect()
}

/// The reference's ordinal for a series number: only 1, 2 and 3 get
/// `st`, `nd` and `rd`.
fn ordinal(number: &str) -> String {
    let suffix = match number {
        "1" => "st",
        "2" => "nd",
        "3" => "rd",
        _ => "th",
    };
    format!("{number}{suffix}")
}

/// BibLaTeX language names (`langid`, `hyphenation`) as IETF tags.
fn ietf_language(name: &str) -> String {
    match name {
        "english" | "american" | "usenglish" | "canadian" => "en-US",
        "british" | "ukenglish" | "australian" | "newzealand" => "en-GB",
        "afrikaans" => "af-ZA",
        "arabic" => "ar",
        "basque" => "eu",
        "bulgarian" => "bg-BG",
        "catalan" => "ca-AD",
        "croatian" => "hr-HR",
        "czech" => "cs-CZ",
        "danish" => "da-DK",
        "dutch" => "nl-NL",
        "estonian" => "et-EE",
        "finnish" => "fi-FI",
        "canadien" | "acadian" => "fr-CA",
        "french" | "francais" => "fr-FR",
        "austrian" | "naustrian" => "de-AT",
        "german" | "germanb" | "ngerman" => "de-DE",
        "greek" | "polutonikogreek" => "el-GR",
        "hebrew" => "he-IL",
        "hungarian" | "magyar" => "hu-HU",
        "icelandic" => "is-IS",
        "italian" => "it-IT",
        "japanese" => "ja-JP",
        "latin" => "la",
        "latvian" => "lv-LV",
        "lithuanian" => "lt-LT",
        "mongolian" => "mn-MN",
        "norsk" => "nb-NO",
        "nynorsk" => "nn-NO",
        "farsi" => "fa-IR",
        "polish" => "pl-PL",
        "brazil" | "brazilian" => "pt-BR",
        "portugues" | "portuguese" => "pt-PT",
        "romanian" => "ro-RO",
        "russian" => "ru-RU",
        "serbian" | "serbianc" => "sr-RS",
        "slovak" => "sk-SK",
        "slovene" => "sl-SL",
        "spanish" => "es-ES",
        "swedish" => "sv-SE",
        "thai" => "th-TH",
        "turkish" => "tr-TR",
        "ukrainian" => "uk-UA",
        "vietnamese" => "vi-VN",
        other => other,
    }
    .to_owned()
}

fn parse_options(text: &str) -> Options {
    text.split(',')
        .map(|option| {
            let (key, value) = option.split_once('=').unwrap_or((option, ""));
            (key.trim().to_lowercase(), value.trim().to_lowercase())
        })
        .collect()
}

fn option<'a>(options: &'a Options, key: &str) -> Option<&'a str> {
    options
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

/// An integer as Haskell's `read` accepts it: optional surrounding
/// whitespace and an optional leading minus sign.
fn read_int(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.starts_with('+') {
        return None;
    }
    text.parse().ok()
}

fn parse_month(text: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let lowercase = text.to_lowercase();
    match MONTHS.iter().position(|month| *month == lowercase) {
        Some(index) => Some(index as i64 + 1),
        None => read_int(text),
    }
}

impl<'a> Entry<'a> {
    fn raw(&self, name: &str) -> Option<&'a str> {
        self.item.fields.get(name).map(String::as_str)
    }

    fn has(&self, name: &str) -> bool {
        self.item.fields.contains_key(name)
    }

    /// A field read as LaTeX; its paragraphs are concatenated.
    fn field(&self, name: &str) -> Option<Vec<Inline>> {
        self.raw(name)
            .and_then(latex::paragraphs)
            .map(|paragraphs| paragraphs.concat())
    }

    fn title(&self, name: &str) -> Option<Vec<Inline>> {
        let inlines = self.field(name)?;
        Some(if self.sentence_case {
            sentence_case(inlines)
        } else {
            inlines
        })
    }

    /// The title of a periodical, whose case is never changed.
    fn periodical_title(&self, name: &str) -> Option<Vec<Inline>> {
        self.field(name).map(mark_protected)
    }

    /// A one-paragraph field split at ` and `.
    fn literal_list(&self, name: &str) -> Option<Vec<Vec<Inline>>> {
        let mut paragraphs = latex::paragraphs(self.raw(name)?)?;
        if paragraphs.len() != 1 {
            return None;
        }
        Some(split_by_and(paragraphs.remove(0)))
    }

    /// A literal list joined with `; `.
    fn joined_list(&self, name: &str) -> Option<Vec<Inline>> {
        let items = self.literal_list(name)?;
        let mut joined = Vec::new();
        for (index, item) in items.into_iter().enumerate() {
            if index > 0 {
                joined.push(Inline::Str(";".into()));
                joined.push(Inline::Space);
            }
            joined.extend(item);
        }
        Some(joined)
    }

    fn set(&mut self, name: &str, value: Option<MetaValue>) {
        if let Some(value) = value {
            self.variables.insert(name.into(), value);
        }
    }

    fn set_inlines(&mut self, name: &str, value: Option<Vec<Inline>>) {
        self.set(name, value.map(MetaValue::Inlines));
    }

    fn set_text(&mut self, name: &str, value: Option<&str>) {
        self.set(name, value.map(|text| MetaValue::String(text.to_owned())));
    }

    fn read(&mut self) {
        let entry_type = self.item.entry_type.as_str();
        let (reference_type, genre) = self.type_and_genre();
        self.variables
            .insert("type".into(), MetaValue::String(reference_type.into()));
        self.set_text("genre", genre.as_deref());
        self.set_text("other-ids", self.raw("ids"));

        let language = self.language();
        self.sentence_case = language.as_ref().is_none_or(|tag| tag.starts_with("en-"));
        self.set_text("language", language.as_deref());

        let options = self.raw("options").map(parse_options).unwrap_or_default();
        self.read_names(&options);
        self.read_dates();
        self.read_locators(entry_type);
        let subtitle_or_addon = self.read_titles(entry_type);
        self.read_short_title(entry_type, subtitle_or_addon);
        self.read_publication(entry_type, reference_type);
        self.read_identifiers(&options);
        self.read_notes(entry_type);
    }

    fn type_and_genre(&self) -> (&'static str, Option<String>) {
        let type_field = self.raw("type").map(resolve_key).unwrap_or_default();
        let subtype = self.raw("entrysubtype").unwrap_or_default();
        let is_event = self.has("eventdate") || self.has("eventtitle") || self.has("venue");
        let entry_type = self.item.entry_type.as_str();
        let reference_type = match entry_type {
            "article" | "periodical" | "suppperiodical" => match subtype {
                "magazine" => "article-magazine",
                "newspaper" => "article-newspaper",
                _ => "article-journal",
            },
            "book" | "bookinbook" | "collection" | "manual" | "mvbook" | "mvcollection"
            | "mvproceedings" | "mvreference" | "proceedings" | "reference" | "commentary" => {
                "book"
            }
            "booklet" => "pamphlet",
            "dataset" | "data" => "dataset",
            "electronic" | "online" | "www" => "webpage",
            "inbook" | "incollection" | "suppbook" | "suppcollection" => "chapter",
            "inreference" => "entry-encyclopedia",
            "inproceedings" => "paper-conference",
            "mastersthesis" | "phdthesis" | "thesis" => "thesis",
            "patent" => "patent",
            "report" | "techreport" => "report",
            "software" => "software",
            "unpublished" if is_event => "speech",
            "unpublished" => "manuscript",
            "artwork" | "image" => "graphic",
            "audio" | "music" => "song",
            "jurisdiction" => "legal_case",
            "legislation" | "standard" => "legislation",
            "legal" => "treaty",
            "letter" | "letters" => "personal_communication",
            "movie" | "video" => "motion_picture",
            "performance" => "speech",
            "review" => "review",
            "newsarticle" => "article-newspaper",
            _ => "",
        };
        let genre = if !type_field.is_empty() {
            Some(type_field.to_owned())
        } else {
            match entry_type {
                "mastersthesis" => Some(resolve_key("mathesis").to_owned()),
                "phdthesis" => Some(resolve_key("phdthesis").to_owned()),
                _ => None,
            }
        };
        (reference_type, genre)
    }

    fn language(&self) -> Option<String> {
        let language = match self.raw("langid") {
            Some(langid) => {
                let langid = langid.trim().to_lowercase();
                let variant = self
                    .field("langidopts")
                    .map(|options| stringify(&options).trim().to_lowercase())
                    .unwrap_or_default();
                match (langid.as_str(), variant.as_str()) {
                    ("english", "variant=british" | "variant=uk") => "british".to_owned(),
                    ("english", "variant=american" | "variant=us" | "variant=usmax") => {
                        "american".to_owned()
                    }
                    ("english", "variant=australian") => "australian".to_owned(),
                    ("english", "variant=newzealand") => "newzealand".to_owned(),
                    _ => langid,
                }
            }
            None => self.raw("hyphenation")?.to_owned(),
        };
        Some(ietf_language(&language.to_lowercase()))
    }

    fn read_names(&mut self, options: &Options) {
        // Both profiles split particles from family names the same way.
        let names = |entry: &Self, field: &str| entry.names(field, options);
        let author = names(self, "author");
        let container_author = names(self, "bookauthor");
        let translator = names(self, "translator");
        let editor = names(self, "editor");
        let director = names(self, "director");
        let (editor, director) = if self.raw("editortype") == Some("director") {
            (None, editor)
        } else {
            (editor, director)
        };
        self.set("author", author);
        self.set("editor", editor);
        self.set("translator", translator);
        self.set("director", director);
        self.set("container-author", container_author);
    }

    fn names(&self, field: &str, options: &Options) -> Option<MetaValue> {
        let mut paragraphs = latex::paragraphs(self.raw(field)?.trim())?;
        if paragraphs.len() != 1 {
            return None;
        }
        let names = split_by_and(paragraphs.remove(0))
            .into_iter()
            .map(|name| super::names::name(name, options))
            .filter(|name| !matches!(name, MetaValue::Map(parts) if parts.is_empty()))
            .collect();
        Some(MetaValue::List(names))
    }

    fn read_dates(&mut self) {
        let issued = self.date("date").or_else(|| self.old_date(""));
        if issued.as_ref().and_then(|date| date.literal.as_deref()) == Some("forthcoming") {
            self.variables.insert(
                "status".into(),
                MetaValue::Inlines(vec![Inline::Str("forthcoming".into())]),
            );
        }
        let event_date = self.date("eventdate").or_else(|| self.old_date("event"));
        let original_date = self.date("origdate").or_else(|| self.old_date("orig"));
        let accessed = self.date("urldate").or_else(|| self.old_date("url"));
        for (name, date) in [
            ("issued", issued),
            ("event-date", event_date),
            ("original-date", original_date),
            ("accessed", accessed),
        ] {
            self.set(
                name,
                date.map(|date| match date.literal {
                    Some(literal) if literal.contains('/') => MetaValue::Map(BTreeMap::from([(
                        "literal".into(),
                        MetaValue::String(literal),
                    )])),
                    _ => MetaValue::String(date.render()),
                }),
            );
        }
    }

    /// An EDTF date field; `~` read as a no-break space is restored.
    fn date(&self, field: &str) -> Option<CslDate> {
        let text = stringify(&self.field(field)?).replace('\u{a0}', "~");
        if !text.is_empty() && text.trim().is_empty() {
            return None;
        }
        edtf(&text)
    }

    fn old_date(&self, prefix: &str) -> Option<CslDate> {
        let number = |name: &str| self.raw(&format!("{prefix}{name}")).and_then(read_int);
        let month = |name: &str| self.raw(&format!("{prefix}{name}")).and_then(parse_month);
        let parts =
            |year: Option<i64>, month: Option<i64>, day: Option<i64>| match (year, month, day) {
                (None, _, _) => Vec::new(),
                (Some(year), None, _) => vec![year],
                (Some(year), Some(month), None) => vec![year, month],
                (Some(year), Some(month), Some(day)) => vec![year, month, day],
            };
        let start = parts(number("year"), month("month"), number("day"));
        let end = parts(number("endyear"), month("endmonth"), number("endday"));
        let parts: Vec<_> = [start, end]
            .into_iter()
            .filter(|parts| !parts.is_empty())
            .collect();
        let literal = if parts.is_empty() {
            Some(self.raw(&format!("{prefix}year"))?.to_owned())
        } else {
            None
        };
        Some(CslDate {
            parts,
            circa: false,
            literal,
        })
    }

    fn read_locators(&mut self, entry_type: &str) {
        let pages = self.field("pages").map(|pages| {
            pages
                .into_iter()
                .map(|inline| match inline {
                    Inline::Str(text) => Inline::Str(text.replace('\u{2013}', "-")),
                    other => other,
                })
                .collect()
        });
        self.set_inlines("page", pages);
        self.set_inlines("number-of-pages", self.field("pagetotal"));
        let volume = match (self.field("volume"), self.field("part")) {
            (Some(volume), Some(part)) => {
                let mut joined = Inlines(volume, false);
                joined.push(Inline::Str(".".into()));
                joined.append(part);
                Some(joined.0)
            }
            (volume, part) => volume.or(part),
        };
        self.set_inlines("volume", volume);
        self.set_inlines("number-of-volumes", self.field("volumes"));
        self.set_inlines("chapter-number", self.field("chapter"));
        self.set_inlines("edition", self.field("edition"));
        self.set_inlines("version", self.field("version"));

        // `issue` is only read together with `number`.
        let Some(number) = self.field("number") else {
            return;
        };
        const COLLECTION_NUMBERED: [&str; 15] = [
            "book",
            "collection",
            "proceedings",
            "reference",
            "mvbook",
            "mvcollection",
            "mvproceedings",
            "mvreference",
            "bookinbook",
            "inbook",
            "incollection",
            "inproceedings",
            "inreference",
            "suppbook",
            "suppcollection",
        ];
        if COLLECTION_NUMBERED.contains(&entry_type) {
            self.set_inlines("collection-number", Some(number));
        } else if is_article(entry_type) {
            let issue = match self.field("issue") {
                Some(issue) => concat_with(',', vec![number, issue]),
                None => number,
            };
            self.set_inlines("issue", Some(issue));
        } else {
            self.set_inlines("number", Some(number));
        }
    }

    /// Read the title variables; returns whether a subtitle or title addon
    /// was found, which decides how the short title is derived.
    fn read_titles(&mut self, entry_type: &str) -> bool {
        let periodical = entry_type == "periodical";
        let has_main = self.has("maintitle");
        let chapterlike = is_chapterlike(entry_type);
        let main_volume = has_main && !chapterlike;
        let main_chapter = has_main && chapterlike;
        let pick = |entry: &Self, choices: &[(bool, &str)]| {
            choices
                .iter()
                .filter(|(enabled, _)| *enabled)
                .find_map(|(_, field)| entry.title(field))
        };
        let periodical_title = |entry: &Self, choices: &[(bool, &str)]| {
            choices
                .iter()
                .filter(|(enabled, _)| *enabled)
                .find_map(|(_, field)| entry.periodical_title(field))
        };

        let title = pick(
            self,
            &[
                (periodical, "issuetitle"),
                (main_volume, "maintitle"),
                (true, "title"),
            ],
        );
        // With a main title (outside chapters) the entry's own subtitle and
        // addon belong to the volume title, not the title.
        let subtitle = pick(
            self,
            &[
                (periodical, "issuesubtitle"),
                (main_volume, "mainsubtitle"),
                (!main_volume, "subtitle"),
            ],
        )
        .unwrap_or_default();
        let title_addon = pick(
            self,
            &[
                (main_volume, "maintitleaddon"),
                (!main_volume, "titleaddon"),
            ],
        )
        .unwrap_or_default();
        let subtitle_or_addon = non_empty(&subtitle) || non_empty(&title_addon);
        let volume_title = pick(self, &[(main_volume, "title"), (main_chapter, "booktitle")]);
        let volume_subtitle = pick(
            self,
            &[(main_volume, "subtitle"), (main_chapter, "booksubtitle")],
        )
        .unwrap_or_default();
        let volume_addon = pick(
            self,
            &[
                (main_volume, "titleaddon"),
                (main_chapter, "booktitleaddon"),
            ],
        )
        .unwrap_or_default();

        let container_title = if periodical {
            self.periodical_title("title")
        } else {
            None
        }
        .or_else(|| {
            pick(
                self,
                &[(chapterlike, "maintitle"), (chapterlike, "booktitle")],
            )
        })
        .or_else(|| periodical_title(self, &[(true, "journaltitle"), (true, "journal")]));
        let container_subtitle = if periodical {
            self.periodical_title("subtitle")
        } else {
            None
        }
        .or_else(|| {
            pick(
                self,
                &[(chapterlike, "mainsubtitle"), (chapterlike, "booksubtitle")],
            )
        })
        .or_else(|| self.periodical_title("journalsubtitle"))
        .unwrap_or_default();
        let container_addon = if periodical {
            self.periodical_title("titleaddon")
        } else {
            None
        }
        .or_else(|| {
            pick(
                self,
                &[
                    (chapterlike, "maintitleaddon"),
                    (chapterlike, "booktitleaddon"),
                ],
            )
        })
        .unwrap_or_default();
        let container_short = if periodical && !has_main {
            self.field("shorttitle")
        } else {
            None
        }
        .or_else(|| self.periodical_title("shortjournal"));

        let full = |title: Vec<Inline>, subtitle: Vec<Inline>, addon: Vec<Inline>| {
            concat_with('.', vec![concat_with(':', vec![title, subtitle]), addon])
        };
        self.set_inlines(
            "title",
            title.map(|title| full(title, subtitle, title_addon)),
        );
        self.set_inlines(
            "volume-title",
            volume_title.map(|title| full(title, volume_subtitle, volume_addon)),
        );
        self.set_inlines(
            "container-title",
            container_title.map(|title| full(title, container_subtitle, container_addon)),
        );
        self.set_inlines("container-title-short", container_short);
        self.set_inlines("collection-title", self.series_title());
        self.set_inlines("event", self.title("eventtitle"));
        self.set_inlines("original-title", self.title("origtitle"));
        subtitle_or_addon
    }

    /// The series; a bare number becomes `Nth series`.
    fn series_title(&self) -> Option<Vec<Inline>> {
        let series = resolve_keys(self.field("series")?);
        let series = match series.as_slice() {
            [Inline::Str(number)] if number.chars().all(|c| c.is_ascii_digit()) => vec![
                Inline::Str(ordinal(number)),
                Inline::Space,
                Inline::Str(resolve_key("jourser").to_owned()),
            ],
            _ => series,
        };
        Some(if self.sentence_case {
            sentence_case(series)
        } else {
            series
        })
    }

    fn read_short_title(&mut self, entry_type: &str, subtitle_or_addon: bool) {
        let has_main = self.has("maintitle");
        let short = if !has_main || is_chapterlike(entry_type) {
            self.title("shorttitle")
        } else {
            None
        }
        .or_else(|| {
            let require_colon = !subtitle_or_addon || has_main;
            let title = split_str_when(self.title("title")?, |c| c == ':');
            let colon = Inline::Str(":".into());
            if require_colon && !title.contains(&colon) {
                return None;
            }
            Some(
                title
                    .into_iter()
                    .take_while(|inline| *inline != colon)
                    .collect(),
            )
        });
        self.set_inlines("title-short", short);
    }

    fn read_publication(&mut self, entry_type: &str, reference_type: &str) {
        let bibtex = matches!(self.profile, Profile::Bibtex);
        let publishers: Vec<_> = [
            "school",
            "institution",
            "organization",
            "howpublished",
            "publisher",
        ]
        .into_iter()
        .filter_map(|field| {
            if bibtex || field == "howpublished" {
                self.field(field)
            } else {
                self.joined_list(field)
            }
        })
        .collect();
        if !publishers.is_empty() {
            self.set_inlines("publisher", Some(concat_with(';', publishers)));
        }
        self.set_inlines("original-publisher", self.field("origpublisher"));
        self.set_inlines("event-place", self.field("venue"));
        let address = if bibtex {
            self.field("address")
        } else {
            self.joined_list("address").or_else(|| {
                (entry_type != "patent")
                    .then(|| self.joined_list("location"))
                    .flatten()
            })
        };
        self.set_inlines("publisher-place", address);
        let original_place = if bibtex {
            self.field("origlocation")
        } else {
            self.joined_list("origlocation")
        };
        self.set_inlines("original-publisher-place", original_place);
        if reference_type == "patent" {
            let jurisdiction = self
                .literal_list("location")
                .map(|places| concat_with(';', places.into_iter().map(resolve_keys).collect()));
            self.set_inlines("jurisdiction", jurisdiction);
        }
    }

    fn read_identifiers(&mut self, options: &Options) {
        // `url=false` drops the URL, except from an `@online` entry.
        let url = if option(options, "url") != Some("false") || self.item.entry_type == "online" {
            self.raw("url").map(str::to_owned)
        } else {
            None
        }
        .or_else(|| {
            let base = match self.raw("eprinttype")?.to_lowercase().as_str() {
                "arxiv" => "https://arxiv.org/abs/",
                "jstor" => "https://www.jstor.org/stable/",
                "pubmed" => "https://www.ncbi.nlm.nih.gov/pubmed/",
                "googlebooks" => "https://books.google.com?id=",
                _ => return None,
            };
            Some(format!("{base}{}", self.raw("eprint")?))
        });
        self.set_text("url", url.as_deref());
        if option(options, "doi") != Some("false") {
            self.set_text("doi", self.raw("doi"));
        }
        self.set_text("isbn", self.raw("isbn"));
        self.set_text("issn", self.raw("issn"));
        self.set_text("pmcid", self.raw("pmcid"));
        self.set_text("pmid", self.raw("pmid"));
        self.set_text("call-number", self.raw("library"));
    }

    fn read_notes(&mut self, entry_type: &str) {
        self.set_inlines(
            "annote",
            self.field("annotation").or_else(|| self.field("annote")),
        );
        self.set_inlines("abstract", self.field("abstract"));
        self.set_inlines("keyword", self.field("keywords"));
        let note = if entry_type == "periodical" {
            None
        } else {
            self.field("note")
        };
        let addendum = match self.profile {
            Profile::Bibtex => None,
            Profile::Biblatex => self.field("addendum"),
        };
        let notes: Vec<_> = note.into_iter().chain(addendum).collect();
        if !notes.is_empty() {
            self.set_inlines("note", Some(concat_with('.', notes)));
        }
        if let Some(status) = self.field("pubstate") {
            self.set_inlines("status", Some(resolve_keys(status)));
        }
    }
}

fn is_article(entry_type: &str) -> bool {
    matches!(
        entry_type,
        "article" | "periodical" | "suppperiodical" | "review"
    )
}

fn is_chapterlike(entry_type: &str) -> bool {
    matches!(
        entry_type,
        "inbook" | "incollection" | "inproceedings" | "inreference" | "bookinbook"
    )
}
