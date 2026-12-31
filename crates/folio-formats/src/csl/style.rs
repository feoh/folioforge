//! CSL styles parsed into the elements the citation processor evaluates.

use super::locale::Locale;
use crate::xml_tree::{self, Content, Element as Xml};
use folio_core::model::ValidationLimits;
use std::collections::HashMap;
use std::rc::Rc;

/// Deepest element nesting accepted in a style.
const MAX_STYLE_DEPTH: usize = 128;

/// Bytes in the attributes of an element, which its evaluation may copy.
fn attribute_text(source: &Xml) -> usize {
    source.attributes.iter().map(|(_, value)| value.len()).sum()
}

/// Like [`attribute_text`], with the elements inside that are not evaluated on
/// their own.
pub(super) fn text_with_parts(source: &Xml) -> usize {
    let parts = source.elements().filter(|part| part.name != "substitute");
    attribute_text(source) + parts.map(text_with_parts).sum::<usize>()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Format {
    pub(super) italic: Option<bool>,
    pub(super) bold: Option<bool>,
    pub(super) small_caps: Option<bool>,
    pub(super) underline: Option<bool>,
    pub(super) vertical: Option<Vertical>,
    pub(super) display: Option<Display>,
    pub(super) text_case: Option<TextCase>,
    pub(super) quotes: bool,
    pub(super) strip_periods: bool,
    pub(super) prefix: String,
    pub(super) suffix: String,
    pub(super) delimiter: String,
    /// Whether the style gives a delimiter, even an empty one.
    pub(super) has_delimiter: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Vertical {
    Baseline,
    Superscript,
    Subscript,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Display {
    Block,
    LeftMargin,
    RightInline,
    Indent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TextCase {
    Lowercase,
    Uppercase,
    CapitalizeFirst,
    CapitalizeAll,
    Sentence,
    Title,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum TermForm {
    Long,
    Short,
    Symbol,
    Verb,
    VerbShort,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Plural {
    Contextual,
    Always,
    Never,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum NumberForm {
    Numeric,
    Ordinal,
    LongOrdinal,
    Roman,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DatePartName {
    Year,
    Month,
    Day,
}

#[derive(Clone, Debug)]
pub(super) struct DatePart {
    pub(super) name: DatePartName,
    pub(super) form: String,
    pub(super) range_delimiter: Option<String>,
    pub(super) format: Format,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Label {
    pub(super) variable: String,
    pub(super) form: TermForm,
    pub(super) plural: Plural,
    pub(super) format: Format,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum LocalizedDate {
    Text,
    Numeric,
}

#[derive(Clone, Debug)]
pub(super) enum Kind {
    Variable {
        name: String,
        short: bool,
    },
    Macro(String),
    Term {
        name: String,
        form: TermForm,
        plural: bool,
    },
    Value(String),
    Number {
        variable: String,
        form: NumberForm,
    },
    Label(Label),
    Date(DateElement),
    Names(Box<Names>),
    Group(Vec<Element>),
    Choose(Vec<Branch>),
}

#[derive(Clone, Debug)]
pub(super) struct Element {
    pub(super) kind: Kind,
    pub(super) format: Format,
    /// Bytes in its attributes.
    pub(super) text: usize,
}

#[derive(Clone, Debug)]
pub(super) struct DateElement {
    pub(super) variable: String,
    pub(super) localized: Option<LocalizedDate>,
    pub(super) parts: Vec<DatePart>,
    pub(super) delimiter: String,
    /// The parts that a localized date shows, from `date-parts`.
    pub(super) shown: ShownParts,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ShownParts {
    YearMonthDay,
    YearMonth,
    Year,
}

#[derive(Clone, Debug)]
pub(super) struct Names {
    pub(super) variables: Vec<String>,
    pub(super) options: NameOptions,
    pub(super) has_name: bool,
    pub(super) name_format: Format,
    pub(super) family: Option<Format>,
    pub(super) given: Option<Format>,
    pub(super) et_al: Option<EtAl>,
    pub(super) label: Option<Label>,
    pub(super) label_first: bool,
    pub(super) substitute: Rc<[Element]>,
    /// Bytes in the attributes of this and of its parts.
    pub(super) text: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct EtAl {
    pub(super) term: String,
    pub(super) format: Format,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum And {
    Text,
    Symbol,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Precedes {
    Contextual,
    AfterInvertedName,
    Always,
    Never,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum NameForm {
    Long,
    Short,
    Count,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SortOrder {
    First,
    All,
}

/// Name attributes, which a style, an area and a `cs:name` may each set.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct NameOptions {
    pub(super) and: Option<And>,
    pub(super) delimiter: Option<String>,
    pub(super) names_delimiter: Option<String>,
    pub(super) precedes_et_al: Option<Precedes>,
    pub(super) precedes_last: Option<Precedes>,
    pub(super) et_al_min: Option<usize>,
    pub(super) et_al_use_first: Option<usize>,
    pub(super) et_al_subsequent_min: Option<usize>,
    pub(super) et_al_subsequent_use_first: Option<usize>,
    pub(super) et_al_use_last: Option<bool>,
    pub(super) form: Option<NameForm>,
    pub(super) initialize: Option<bool>,
    pub(super) initialize_with: Option<String>,
    pub(super) sort_order: Option<SortOrder>,
    pub(super) sort_separator: Option<String>,
}

impl NameOptions {
    /// Bytes in these options.
    pub(super) fn text(&self) -> usize {
        [
            &self.delimiter,
            &self.names_delimiter,
            &self.initialize_with,
            &self.sort_separator,
        ]
        .into_iter()
        .flatten()
        .map(String::len)
        .sum()
    }

    /// These options where set, and `outer` for the rest.
    pub(super) fn or(&self, outer: &Self) -> Self {
        Self {
            and: self.and.or(outer.and),
            delimiter: self.delimiter.clone().or_else(|| outer.delimiter.clone()),
            names_delimiter: self
                .names_delimiter
                .clone()
                .or_else(|| outer.names_delimiter.clone()),
            precedes_et_al: self.precedes_et_al.or(outer.precedes_et_al),
            precedes_last: self.precedes_last.or(outer.precedes_last),
            et_al_min: self.et_al_min.or(outer.et_al_min),
            et_al_use_first: self.et_al_use_first.or(outer.et_al_use_first),
            et_al_subsequent_min: self.et_al_subsequent_min.or(outer.et_al_subsequent_min),
            et_al_subsequent_use_first: self
                .et_al_subsequent_use_first
                .or(outer.et_al_subsequent_use_first),
            et_al_use_last: self.et_al_use_last.or(outer.et_al_use_last),
            form: self.form.or(outer.form),
            initialize: self.initialize.or(outer.initialize),
            initialize_with: self
                .initialize_with
                .clone()
                .or_else(|| outer.initialize_with.clone()),
            sort_order: self.sort_order.or(outer.sort_order),
            sort_separator: self
                .sort_separator
                .clone()
                .or_else(|| outer.sort_separator.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Match {
    All,
    Any,
    None,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Position {
    First,
    Subsequent,
    Ibid,
    IbidWithLocator,
    NearNote,
}

#[derive(Clone, Debug)]
pub(super) enum Condition {
    Disambiguate,
    IsNumeric(String),
    IsUncertainDate(String),
    /// Any of these labels. An item has only one, so `match="all"` does not
    /// ask for them all; the same goes for types.
    Locator(Vec<String>),
    Position(Position),
    Type(Vec<String>),
    Variable(String),
    /// An attribute value that no item can satisfy.
    Never,
}

#[derive(Clone, Debug)]
pub(super) struct Branch {
    pub(super) matching: Match,
    pub(super) conditions: Vec<Condition>,
    pub(super) children: Vec<Element>,
    /// Bytes in its attributes.
    pub(super) text: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Collapse {
    CitationNumber,
    Year,
    YearSuffix,
    YearSuffixRanged,
}

impl Collapse {
    /// Whether items with the same names are grouped.
    pub(super) fn is_by_year(self) -> bool {
        self != Self::CitationNumber
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum GivenNameRule {
    AllNames,
    AllNamesWithInitials,
    PrimaryName,
    PrimaryNameWithInitials,
    #[default]
    ByCite,
}

impl GivenNameRule {
    /// Whether only the first name of a list gets a given name.
    pub(super) fn is_primary(self) -> bool {
        matches!(self, Self::PrimaryName | Self::PrimaryNameWithInitials)
    }

    /// Whether short names never show more of a given name than its initials.
    pub(super) fn is_with_initials(self) -> bool {
        matches!(
            self,
            Self::AllNamesWithInitials | Self::PrimaryNameWithInitials
        )
    }
}

#[derive(Clone, Debug)]
pub(super) enum SortTarget {
    Variable(String),
    Macro(String),
}

#[derive(Clone, Debug)]
pub(super) struct SortKey {
    pub(super) target: SortTarget,
    pub(super) descending: bool,
    pub(super) names: NameOptions,
}

/// `cs:citation` or `cs:bibliography`.
#[derive(Clone, Debug, Default)]
pub(super) struct Area {
    pub(super) names: NameOptions,
    /// The same for names inside a sort key, which settings of the whole style
    /// do not apply to.
    pub(super) sort_names: NameOptions,
    pub(super) sort: Vec<SortKey>,
    pub(super) format: Format,
    pub(super) children: Vec<Element>,
    /// Bytes in the attributes that apply to every reference.
    pub(super) text: usize,
}

#[derive(Clone, Debug, Default)]
pub(super) struct CitationOptions {
    pub(super) collapse: Option<Collapse>,
    pub(super) cite_group_delimiter: Option<String>,
    pub(super) after_collapse_delimiter: Option<String>,
    pub(super) year_suffix_delimiter: Option<String>,
    pub(super) add_names: bool,
    pub(super) add_given_name: bool,
    pub(super) given_name_rule: GivenNameRule,
    pub(super) add_year_suffix: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum SubstituteRule {
    #[default]
    CompleteAll,
    CompleteEach,
    PartialEach,
    PartialFirst,
}

#[derive(Clone, Debug, Default)]
pub(super) struct BibliographyOptions {
    pub(super) hanging_indent: bool,
    pub(super) line_spacing: Option<i64>,
    pub(super) entry_spacing: Option<i64>,
    pub(super) second_field_align: bool,
    pub(super) subsequent_author_substitute: Option<String>,
    pub(super) substitute_rule: SubstituteRule,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum DemoteParticle {
    Never,
    SortOnly,
    #[default]
    DisplayAndSort,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PageRange {
    Chicago15,
    Chicago16,
    Expanded,
    Minimal,
    MinimalTwo,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Style {
    pub(super) is_note: bool,
    /// Whether later citations of a reference may look different.
    pub(super) varies_by_position: bool,
    pub(super) default_locale: Option<String>,
    pub(super) demote: DemoteParticle,
    pub(super) initialize_with_hyphen: bool,
    pub(super) page_range: Option<PageRange>,
    pub(super) macros: HashMap<String, Vec<Element>>,
    pub(super) locales: Vec<Locale>,
    pub(super) citation: Area,
    pub(super) citation_options: CitationOptions,
    pub(super) bibliography: Option<Area>,
    pub(super) bibliography_options: BibliographyOptions,
}

/// The parent of a dependent style, as its identifier.
pub(super) enum Parsed {
    Independent(Box<Style>),
    Dependent(String),
}

/// Whether anything in the style depends on where a work was cited before.
fn varies_by_position(element: &Xml) -> bool {
    element
        .attributes
        .iter()
        .any(|(name, _)| name == "position" || name.starts_with("et-al-subsequent-"))
        || element.elements().any(varies_by_position)
}

pub(super) fn parse(source: &str) -> Result<Parsed, String> {
    let limits = ValidationLimits {
        max_depth: MAX_STYLE_DEPTH,
        ..ValidationLimits::default()
    };
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let content = xml_tree::parse(source, limits)?;
    let root = root_element(&content).ok_or("the file has no root element")?;
    if root.name != "style" {
        return Err(format!("expected a style element, found {}", root.name));
    }
    let parent = root.child("info").and_then(|info| {
        info.named("link")
            .find(|link| link.value("rel") == "independent-parent")
            .map(|link| link.value("href").to_owned())
    });
    if let Some(parent) = parent {
        return Ok(Parsed::Dependent(parent));
    }
    let outer = name_options(root, true);
    let outer_text = attribute_text(root);
    let mut style = Style {
        // A style without a class counts as a note style.
        is_note: root.attribute("class").is_none_or(|class| class == "note"),
        varies_by_position: varies_by_position(root),
        default_locale: root.attribute("default-locale").map(str::to_owned),
        demote: match root.value("demote-non-dropping-particle") {
            "never" => DemoteParticle::Never,
            "sort-only" => DemoteParticle::SortOnly,
            _ => DemoteParticle::DisplayAndSort,
        },
        initialize_with_hyphen: root.value("initialize-with-hyphen") != "false",
        page_range: page_range(root.value("page-range-format")),
        ..Style::default()
    };
    for child in root.elements() {
        match child.name.as_str() {
            "macro" => {
                style
                    .macros
                    .insert(child.value("name").to_owned(), elements(child)?);
            }
            "locale" => style.locales.push(super::locale::read(child)?),
            "citation" => {
                style.citation = area(child, &outer)?;
                style.citation.text += outer_text;
                style.citation_options = citation_options(child);
            }
            "bibliography" => {
                let mut bibliography = area(child, &outer)?;
                bibliography.text += outer_text;
                style.bibliography = Some(bibliography);
                style.bibliography_options = bibliography_options(child);
            }
            _ => {}
        }
    }
    if root.child("citation").is_none() {
        return Err("the style has no citation element".into());
    }
    Ok(Parsed::Independent(Box::new(style)))
}

pub(super) fn root_element(content: &[Content]) -> Option<&Xml> {
    content.iter().find_map(|item| match item {
        Content::Element(element) => Some(element),
        Content::Text(_) => None,
    })
}

fn page_range(value: &str) -> Option<PageRange> {
    match value {
        "chicago" | "chicago-15" => Some(PageRange::Chicago15),
        "chicago-16" => Some(PageRange::Chicago16),
        "expanded" => Some(PageRange::Expanded),
        "minimal" => Some(PageRange::Minimal),
        "minimal-two" => Some(PageRange::MinimalTwo),
        _ => None,
    }
}

fn area(source: &Xml, outer: &NameOptions) -> Result<Area, String> {
    let layout = source
        .child("layout")
        .ok_or_else(|| format!("{} has no layout", source.name))?;
    let mut sort = Vec::new();
    if let Some(keys) = source.child("sort") {
        for key in keys.named("key") {
            let target = match (key.attribute("variable"), key.attribute("macro")) {
                (Some(variable), _) => SortTarget::Variable(variable.to_lowercase()),
                (None, Some(name)) => SortTarget::Macro(name.to_owned()),
                (None, None) => return Err("a sort key names no variable or macro".into()),
            };
            sort.push(SortKey {
                target,
                descending: key.value("sort") == "descending",
                names: NameOptions {
                    et_al_min: number(key, "names-min"),
                    et_al_use_first: number(key, "names-use-first"),
                    et_al_use_last: boolean(key, "names-use-last"),
                    ..NameOptions::default()
                },
            });
        }
    }
    let own = name_options(source, true);
    Ok(Area {
        names: own.or(outer),
        sort_names: own,
        sort,
        format: format(layout),
        children: elements(layout)?,
        text: attribute_text(source) + attribute_text(layout),
    })
}

fn citation_options(source: &Xml) -> CitationOptions {
    let text = |name: &str| source.attribute(name).map(str::to_owned);
    CitationOptions {
        collapse: match source.value("collapse") {
            "citation-number" => Some(Collapse::CitationNumber),
            "year" => Some(Collapse::Year),
            "year-suffix" => Some(Collapse::YearSuffix),
            "year-suffix-ranged" => Some(Collapse::YearSuffixRanged),
            _ => None,
        },
        cite_group_delimiter: text("cite-group-delimiter"),
        after_collapse_delimiter: text("after-collapse-delimiter"),
        year_suffix_delimiter: text("year-suffix-delimiter"),
        add_names: source.value("disambiguate-add-names") == "true",
        add_given_name: source.value("disambiguate-add-givenname") == "true",
        given_name_rule: match source.value("givenname-disambiguation-rule") {
            "all-names" => GivenNameRule::AllNames,
            "all-names-with-initials" => GivenNameRule::AllNamesWithInitials,
            "primary-name" => GivenNameRule::PrimaryName,
            "primary-name-with-initials" => GivenNameRule::PrimaryNameWithInitials,
            _ => GivenNameRule::ByCite,
        },
        add_year_suffix: source.value("disambiguate-add-year-suffix") == "true",
    }
}

fn bibliography_options(source: &Xml) -> BibliographyOptions {
    let spacing = |name: &str| source.value(name).trim().parse().ok();
    BibliographyOptions {
        hanging_indent: source.value("hanging-indent") == "true",
        line_spacing: spacing("line-spacing"),
        entry_spacing: spacing("entry-spacing"),
        second_field_align: matches!(source.value("second-field-align"), "flush" | "margin"),
        subsequent_author_substitute: source
            .attribute("subsequent-author-substitute")
            .map(str::to_owned),
        substitute_rule: match source.value("subsequent-author-substitute-rule") {
            "complete-each" => SubstituteRule::CompleteEach,
            "partial-each" => SubstituteRule::PartialEach,
            "partial-first" => SubstituteRule::PartialFirst,
            _ => SubstituteRule::CompleteAll,
        },
    }
}

fn number(source: &Xml, name: &str) -> Option<usize> {
    source.attribute(name)?.trim().parse().ok()
}

fn boolean(source: &Xml, name: &str) -> Option<bool> {
    source.attribute(name).map(|value| value == "true")
}

/// Read name attributes. On `cs:style`, `cs:citation` and `cs:bibliography`
/// the form and delimiters have their own names.
fn name_options(source: &Xml, inherited: bool) -> NameOptions {
    let text = |name: &str| source.attribute(name).map(str::to_owned);
    let precedes = |name: &str| match source.attribute(name)? {
        "always" => Some(Precedes::Always),
        "never" => Some(Precedes::Never),
        "after-inverted-name" => Some(Precedes::AfterInvertedName),
        _ => Some(Precedes::Contextual),
    };
    let (form, delimiter) = if inherited {
        ("name-form", "name-delimiter")
    } else {
        ("form", "delimiter")
    };
    NameOptions {
        and: source.attribute("and").map(|and| {
            if and == "symbol" {
                And::Symbol
            } else {
                And::Text
            }
        }),
        delimiter: text(delimiter),
        names_delimiter: text("names-delimiter"),
        precedes_et_al: precedes("delimiter-precedes-et-al"),
        precedes_last: precedes("delimiter-precedes-last"),
        et_al_min: number(source, "et-al-min"),
        et_al_use_first: number(source, "et-al-use-first"),
        et_al_subsequent_min: number(source, "et-al-subsequent-min"),
        et_al_subsequent_use_first: number(source, "et-al-subsequent-use-first"),
        et_al_use_last: boolean(source, "et-al-use-last"),
        form: source.attribute(form).map(|form| match form {
            "short" => NameForm::Short,
            "count" => NameForm::Count,
            _ => NameForm::Long,
        }),
        initialize: boolean(source, "initialize"),
        initialize_with: text("initialize-with"),
        sort_order: source
            .attribute("name-as-sort-order")
            .map(|order| match order {
                "all" => SortOrder::All,
                _ => SortOrder::First,
            }),
        sort_separator: text("sort-separator"),
    }
}

pub(super) fn format(source: &Xml) -> Format {
    let toggle = |name: &str, on: &[&str]| source.attribute(name).map(|value| on.contains(&value));
    Format {
        italic: toggle("font-style", &["italic", "oblique"]),
        bold: toggle("font-weight", &["bold"]),
        small_caps: toggle("font-variant", &["small-caps"]),
        underline: toggle("text-decoration", &["underline"]),
        vertical: source.attribute("vertical-align").map(|value| match value {
            "sup" => Vertical::Superscript,
            "sub" => Vertical::Subscript,
            _ => Vertical::Baseline,
        }),
        display: match source.value("display") {
            "block" => Some(Display::Block),
            "left-margin" => Some(Display::LeftMargin),
            "right-inline" => Some(Display::RightInline),
            "indent" => Some(Display::Indent),
            _ => None,
        },
        text_case: match source.value("text-case") {
            "lowercase" => Some(TextCase::Lowercase),
            "uppercase" => Some(TextCase::Uppercase),
            "capitalize-first" => Some(TextCase::CapitalizeFirst),
            "capitalize-all" => Some(TextCase::CapitalizeAll),
            "sentence" => Some(TextCase::Sentence),
            "title" => Some(TextCase::Title),
            _ => None,
        },
        quotes: source.value("quotes") == "true",
        strip_periods: source.value("strip-periods") == "true",
        prefix: source.value("prefix").to_owned(),
        suffix: source.value("suffix").to_owned(),
        delimiter: source.value("delimiter").to_owned(),
        has_delimiter: source.attribute("delimiter").is_some(),
    }
}

pub(super) fn term_form(value: &str) -> TermForm {
    match value {
        "short" => TermForm::Short,
        "symbol" => TermForm::Symbol,
        "verb" => TermForm::Verb,
        "verb-short" => TermForm::VerbShort,
        _ => TermForm::Long,
    }
}

fn elements<T: FromIterator<Element>>(source: &Xml) -> Result<T, String> {
    source.elements().map(element).collect()
}

fn element(source: &Xml) -> Result<Element, String> {
    let variable = || source.value("variable").to_lowercase();
    let kind = match source.name.as_str() {
        "text" => {
            if let Some(name) = source.attribute("variable") {
                Kind::Variable {
                    name: name.to_lowercase(),
                    short: source.value("form") == "short",
                }
            } else if let Some(name) = source.attribute("macro") {
                Kind::Macro(name.to_owned())
            } else if let Some(name) = source.attribute("term") {
                Kind::Term {
                    name: name.to_owned(),
                    form: term_form(source.value("form")),
                    plural: source.value("plural") == "true",
                }
            } else if let Some(value) = source.attribute("value") {
                Kind::Value(value.to_owned())
            } else {
                return Err("a text element has no variable, macro, term or value".into());
            }
        }
        "number" => Kind::Number {
            variable: variable(),
            form: match source.value("form") {
                "ordinal" => NumberForm::Ordinal,
                "long-ordinal" => NumberForm::LongOrdinal,
                "roman" => NumberForm::Roman,
                _ => NumberForm::Numeric,
            },
        },
        "label" => Kind::Label(label(source)),
        "date" => Kind::Date(DateElement {
            variable: variable(),
            localized: match source.value("form") {
                "text" => Some(LocalizedDate::Text),
                "numeric" => Some(LocalizedDate::Numeric),
                _ => None,
            },
            parts: date_parts(source),
            delimiter: source.value("delimiter").to_owned(),
            shown: match source.value("date-parts") {
                "year" => ShownParts::Year,
                "year-month" => ShownParts::YearMonth,
                _ => ShownParts::YearMonthDay,
            },
        }),
        "names" => Kind::Names(Box::new(names(source)?)),
        "group" => Kind::Group(elements(source)?),
        "choose" => Kind::Choose(
            source
                .elements()
                .map(|branch| {
                    Ok(Branch {
                        matching: match branch.value("match") {
                            "any" => Match::Any,
                            "none" => Match::None,
                            _ => Match::All,
                        },
                        conditions: conditions(branch),
                        children: elements(branch)?,
                        text: attribute_text(branch),
                    })
                })
                .collect::<Result<_, String>>()?,
        ),
        other => return Err(format!("unknown rendering element {other}")),
    };
    let text = match kind {
        Kind::Names(_) | Kind::Date(_) => text_with_parts(source),
        _ => attribute_text(source),
    };
    Ok(Element {
        kind,
        format: format(source),
        text,
    })
}

fn label(source: &Xml) -> Label {
    Label {
        variable: source.value("variable").to_lowercase(),
        form: term_form(source.value("form")),
        plural: match source.value("plural") {
            "always" => Plural::Always,
            "never" => Plural::Never,
            _ => Plural::Contextual,
        },
        format: format(source),
    }
}

pub(super) fn date_parts(source: &Xml) -> Vec<DatePart> {
    source
        .named("date-part")
        .filter_map(|part| {
            Some(DatePart {
                name: match part.value("name") {
                    "year" => DatePartName::Year,
                    "month" => DatePartName::Month,
                    "day" => DatePartName::Day,
                    _ => return None,
                },
                form: part.value("form").to_owned(),
                range_delimiter: part.attribute("range-delimiter").map(str::to_owned),
                format: format(part),
            })
        })
        .collect()
}

fn names(source: &Xml) -> Result<Names, String> {
    let name = source.child("name");
    let position = |wanted: &str| source.elements().position(|element| element.name == wanted);
    let part = |wanted: &str| {
        name?
            .named("name-part")
            .find(|part| part.value("name") == wanted)
            .map(format)
    };
    let mut options = name
        .map(|name| name_options(name, false))
        .unwrap_or_default();
    options.names_delimiter = source.attribute("delimiter").map(str::to_owned);
    Ok(Names {
        variables: source
            .value("variable")
            .split_whitespace()
            .map(str::to_lowercase)
            .collect(),
        options,
        has_name: name.is_some(),
        name_format: name.map(format).unwrap_or_default(),
        family: part("family"),
        given: part("given"),
        et_al: source.child("et-al").map(|et_al| EtAl {
            term: et_al.attribute("term").unwrap_or("et-al").to_owned(),
            format: format(et_al),
        }),
        label: source.child("label").map(label),
        label_first: match (position("label"), position("name")) {
            (Some(label), Some(name)) => label < name,
            (Some(_), None) => true,
            _ => false,
        },
        substitute: match source.child("substitute") {
            Some(substitute) => elements(substitute)?,
            None => Rc::default(),
        },
        text: text_with_parts(source),
    })
}

fn conditions(source: &Xml) -> Vec<Condition> {
    let mut conditions = Vec::new();
    let mut each = |name: &str, build: &dyn Fn(&str) -> Condition| {
        for value in source.value(name).split_whitespace() {
            conditions.push(build(value));
        }
    };
    each("disambiguate", &|value| match value {
        "true" => Condition::Disambiguate,
        _ => Condition::Never,
    });
    each("is-numeric", &|value| {
        Condition::IsNumeric(value.to_lowercase())
    });
    each("is-uncertain-date", &|value| {
        Condition::IsUncertainDate(value.to_lowercase())
    });
    each("position", &|value| match value {
        "first" => Condition::Position(Position::First),
        "subsequent" => Condition::Position(Position::Subsequent),
        "ibid" => Condition::Position(Position::Ibid),
        "ibid-with-locator" => Condition::Position(Position::IbidWithLocator),
        "near-note" => Condition::Position(Position::NearNote),
        _ => Condition::Never,
    });
    each("variable", &|value| {
        Condition::Variable(value.to_lowercase())
    });
    let words = |name: &str| {
        source
            .value(name)
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    if source.attribute("locator").is_some() {
        conditions.push(Condition::Locator(words("locator")));
    }
    if source.attribute("type").is_some() {
        conditions.push(Condition::Type(words("type")));
    }
    conditions
}
