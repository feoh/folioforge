//! BibTeX and BibLaTeX writers for the CSL items in a document's
//! `references` metadata.

use super::Profile;
use super::title_case::title_case;
use crate::csl::item::{Date, Item, Name, Variable, items};
use crate::csl::text_inlines;
use crate::latex::engine::Engine;
use crate::layout::blocks::{stringify, wrap_columns};
use crate::layout::text;
use crate::registry::{ArtifactSink, ExtensionOverride, FormatError, FormatOptions, Writer};
use crate::template::{self, TemplateContext};
use crate::tex_layout::{Doc, concat};
use crate::writer::WrapMode;
use folio_core::model::{Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;

/// Continuation lines of a field are indented this much.
const INDENT: usize = 4;

const BIBTEX_FIELDS: [&str; 18] = [
    "author",
    "editor",
    "translator",
    "publisher",
    "title",
    "booktitle",
    "journal",
    "series",
    "edition",
    "volume",
    "number",
    "pages",
    "year",
    "month",
    "address",
    "type",
    "note",
    "annote",
];
const BIBTEX_LINK_FIELDS: [&str; 2] = ["url", "doi"];
const BIBLATEX_FIELDS: [&str; 27] = [
    "author",
    "editor",
    "translator",
    "publisher",
    "title",
    "booktitle",
    "journal",
    "series",
    "edition",
    "volume",
    "number",
    "pages",
    "pagetotal",
    "version",
    "date",
    "eventdate",
    "urldate",
    "address",
    "url",
    "doi",
    "isbn",
    "issn",
    "type",
    "entrysubtype",
    "note",
    "langid",
    "abstract",
];

pub struct BibtexWriter;
pub struct BiblatexWriter;

impl Writer for BibtexWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_bibliography(document, options, Profile::Bibtex, sink)
    }
}

impl Writer for BiblatexWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_bibliography(document, options, Profile::Biblatex, sink)
    }
}

fn write_bibliography(
    document: &Document,
    options: &FormatOptions,
    profile: Profile,
    sink: &mut dyn ArtifactSink,
) -> Result<(), FormatError> {
    let mut latex_options = options.clone();
    latex_options.wrap = WrapMode::None;
    latex_options.standalone = false;
    latex_options.extensions.push(ExtensionOverride {
        name: "smart".to_owned(),
        enabled: false,
    });
    let language = document.metadata.get("lang").and_then(|value| match value {
        MetaValue::Bool(value) => Some(value.to_string()),
        value => crate::notices::language(value).map(|(tag, _)| tag),
    });
    let mut output = String::new();
    for item in items(document) {
        let entry = Entry {
            item: &item,
            profile,
            options: &latex_options,
            language: language.as_deref(),
        };
        let fields = entry.fields()?;
        output.push_str(&format!("@{}{{{},\n", entry.entry_type(), item.id));
        for (index, (name, content)) in fields.iter().enumerate() {
            let field = content
                .clone()
                .then("}")
                .hang(INDENT, format!("  {name} = {{"));
            output.push_str(&field.render(wrap_columns(options)));
            output.push_str(if index + 1 < fields.len() {
                ",\n"
            } else {
                "\n"
            });
        }
        output.push_str("}\n");
    }
    if template::is_wanted(options) {
        let variables = template::with_user_variables(TemplateContext::new(), options)?;
        output = template::fill(profile.name(), options, variables, text(&output))?;
    }
    sink.write_main(output.as_bytes())
        .map_err(|error| FormatError::new("bib", format!("failed writing output: {error}")))
}

struct Entry<'a> {
    item: &'a Item,
    profile: Profile,
    options: &'a FormatOptions,
    language: Option<&'a str>,
}

impl Entry<'_> {
    fn entry_type(&self) -> &'static str {
        let biblatex = matches!(self.profile, Profile::Biblatex);
        match self.item.kind.as_str() {
            "article-journal" | "article-magazine" | "article-newspaper" => "article",
            "book" => "book",
            "chapter" if self.item.names("editor").is_some() => "incollection",
            "chapter" => "inbook",
            "entry-encyclopedia" if biblatex => "inreference",
            "entry-encyclopedia" => "inbook",
            "manuscript" | "speech" => "unpublished",
            "pamphlet" => "booklet",
            "paper-conference" => "inproceedings",
            "report" if biblatex => "report",
            "report" => "techreport",
            "thesis" if self.text("genre").as_deref() == Some("mathesis") => "mastersthesis",
            "thesis" => "phdthesis",
            "dataset" if biblatex => "dataset",
            "graphic" if biblatex => "artwork",
            "legal_case" if biblatex => "jurisdiction",
            "legislation" if biblatex => "legislation",
            "motion_picture" if biblatex => "movie",
            "patent" if biblatex => "patent",
            "personal_communication" if biblatex => "letter",
            "review" if biblatex => "review",
            "software" if biblatex => "software",
            "song" if biblatex => "music",
            "treaty" if biblatex => "legal",
            "webpage" if biblatex => "online",
            _ => "misc",
        }
    }

    fn fields(&self) -> Result<Vec<(&'static str, Doc)>, FormatError> {
        let names: Vec<&'static str> = match self.profile {
            Profile::Bibtex => [&BIBTEX_FIELDS[..], &BIBTEX_LINK_FIELDS[..]].concat(),
            Profile::Biblatex => [&BIBLATEX_FIELDS[..], &["annote"][..]].concat(),
        };
        let mut fields = Vec::new();
        for name in names {
            if let Some(content) = self.field(name)? {
                fields.push((name, content));
            }
        }
        Ok(fields)
    }

    fn field(&self, name: &str) -> Result<Option<Doc>, FormatError> {
        let variable = match name {
            "author" | "editor" | "translator" => {
                return self
                    .item
                    .names(name)
                    .map(|names| self.names(names))
                    .transpose();
            }
            "date" => return self.date("issued"),
            "eventdate" => return self.date("event-date"),
            "urldate" => return self.date("accessed"),
            "year" if self.date_literal("issued").is_some() => return self.date("issued"),
            "year" | "month" => {
                let value = self.item.date("issued").and_then(|date| {
                    if name == "year" {
                        year(date)
                    } else {
                        month(date)
                    }
                });
                return Ok(value.map(Doc::from));
            }
            "url" | "doi" | "isbn" | "issn" => {
                let text = self.text(&name.to_uppercase());
                return Ok(text.map(|text| {
                    let words = text.split_ascii_whitespace().collect::<Vec<_>>();
                    Doc::text(&words.join(" "))
                }));
            }
            "entrysubtype" => {
                let subtype = match self.item.kind.as_str() {
                    "article-magazine" => "magazine",
                    "article-newspaper" => "newspaper",
                    _ => return Ok(None),
                };
                return Ok(Some(subtype.into()));
            }
            "type" => {
                let kind = match self.text("genre").as_deref() {
                    Some("mathesis") => "mastersthesis",
                    Some("phdthesis") => "phdthesis",
                    _ => return Ok(None),
                };
                return Ok(Some(kind.into()));
            }
            "title" => {
                let Some(title) = self.inlines("title") else {
                    return Ok(None);
                };
                return if self.is_english() {
                    self.latex(&title_case(title)).map(Some)
                } else if matches!(self.profile, Profile::Bibtex) {
                    // Keep BibTeX from changing the case of the title.
                    Ok(Some(self.latex(&title)?.inside("{", "}")))
                } else {
                    self.latex(&title).map(Some)
                };
            }
            "booktitle" | "journal" if self.container_field() != Some(name) => return Ok(None),
            // The title of the volume names the book that a part belongs to.
            "booktitle" if self.item.variables.contains_key("volume-title") => "volume-title",
            "booktitle" | "journal" => "container-title",
            "number" => match ["number", "collection-number", "issue"]
                .into_iter()
                .find(|name| self.item.variables.contains_key(*name))
            {
                Some(name) => name,
                None => return Ok(None),
            },
            "address" => "publisher-place",
            "langid" => "language",
            "pages" => "page",
            "pagetotal" => "number-of-pages",
            "series" => "collection-title",
            other => other,
        };
        self.inlines(variable)
            .map(|inlines| self.latex(&inlines))
            .transpose()
    }

    fn container_field(&self) -> Option<&'static str> {
        match self.entry_type() {
            "article" | "review" => Some("journal"),
            "inbook" | "incollection" | "inproceedings" | "inreference" => Some("booktitle"),
            _ => None,
        }
    }

    fn is_english(&self) -> bool {
        let item_language = self.text("language");
        item_language
            .as_deref()
            .or(self.language)
            .is_none_or(|language| {
                // What is no language counts as English.
                crate::notices::language(&MetaValue::String(language.to_owned()))
                    .is_none_or(|(_, primary)| primary == "en")
            })
    }

    fn inlines(&self, variable: &str) -> Option<Vec<Inline>> {
        match self.item.variables.get(variable)? {
            Variable::Text(text) => Some(text_inlines(text)),
            Variable::Rich(inlines) => Some(inlines.clone()),
            Variable::Names(_) | Variable::Date(_) => None,
        }
    }

    fn text(&self, variable: &str) -> Option<String> {
        self.inlines(variable).map(|inlines| stringify(&inlines))
    }

    /// LaTeX whose lines may break at any space.
    fn latex(&self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        let mut engine = Engine::new(self.options, None);
        let source = engine.inlines(inlines).render(None);
        let mut content = Doc::empty();
        // Any space may end a line. No-break spaces are written as commands.
        for (index, word) in source.split_whitespace().enumerate() {
            if index > 0 {
                content.push(Doc::space());
            }
            content.push(word);
        }
        Ok(content)
    }

    fn names(&self, names: &[Name]) -> Result<Doc, FormatError> {
        let rendered = names
            .iter()
            .map(|name| self.name(name))
            .collect::<Result<Vec<_>, _>>()?;
        // The space that an empty name leaves at an end is dropped.
        let is_empty = |name: &Doc| name.render(None).trim().is_empty();
        let leading_empty = rendered.len() > 1 && rendered.first().is_some_and(is_empty);
        let trailing_empty = rendered.len() > 1 && rendered.last().is_some_and(is_empty);
        let mut parts = Vec::new();
        for (index, name) in rendered.into_iter().enumerate() {
            if index > 0 {
                parts.push(Doc::space().then("and").then(Doc::space()));
            }
            parts.push(name);
        }
        if leading_empty {
            parts.drain(..2);
            parts.insert(0, Doc::from("and").then(Doc::space()));
        }
        if trailing_empty {
            parts.pop();
            parts.pop();
            parts.push(Doc::space().then("and"));
        }
        Ok(concat(parts))
    }

    fn name(&self, name: &Name) -> Result<Doc, FormatError> {
        if let Some(literal) = &name.literal {
            return Ok(self.latex(&text_inlines(literal))?.inside("{", "}"));
        }
        let mut text = [&name.non_dropping_particle, &name.family]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(suffix) = &name.suffix {
            if name.comma_suffix {
                text.push_str(" ,");
            }
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(suffix);
        }
        if let Some(given) = &name.given {
            text.push_str(", ");
            text.push_str(given);
        }
        if let Some(particle) = &name.dropping_particle {
            if name.given.is_some() {
                text.push(' ');
            }
            text.push_str(particle);
        }
        self.latex(&text_inlines(&text))
    }

    fn date_literal(&self, variable: &str) -> Option<&str> {
        self.item.date(variable)?.literal.as_deref()
    }

    fn date(&self, variable: &str) -> Result<Option<Doc>, FormatError> {
        let Some(date) = self.item.date(variable) else {
            return Ok(None);
        };
        if let Some(literal) = self.date_literal(variable) {
            return self.latex(&text_inlines(literal)).map(Some);
        }
        let mut text = date
            .parts
            .iter()
            .map(|parts| {
                let parts = if parts.is_empty() { &[0] } else { &parts[..] };
                parts
                    .iter()
                    .map(|part| format!("{part:02}"))
                    .collect::<Vec<_>>()
                    .join("-")
            })
            .collect::<Vec<_>>()
            .join("/");
        if date.circa {
            text.push('~');
        }
        self.latex(&text_inlines(&text)).map(Some)
    }
}

fn year(date: &Date) -> Option<String> {
    let years = date
        .parts
        .iter()
        .map(|parts| format!("{:04}", parts.first().copied().unwrap_or(0)))
        .collect::<Vec<_>>();
    (!years.is_empty()).then(|| years.join("--"))
}

/// The months, if every end of the range has one.
fn month(date: &Date) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let months = date
        .parts
        .iter()
        .map(|parts| {
            let month = *parts.get(1)?;
            let index = usize::try_from(month - 1).ok();
            Some(
                index
                    .and_then(|index| MONTHS.get(index))
                    .map_or_else(|| month.to_string(), |name| (*name).to_owned()),
            )
        })
        .collect::<Option<Vec<_>>>()?;
    (!months.is_empty()).then(|| months.join("--"))
}
