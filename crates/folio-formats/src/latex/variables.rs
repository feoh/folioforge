//! The variables of the LaTeX and Beamer templates.

use super::engine::{Engine, Feature, attribute, is_svg};
use super::escape::babel_name;
use crate::layout::blocks::stringify;
use crate::registry::{FormatOptions, SyntaxHighlighting, TopLevelDivision};
use crate::template::{self, TemplateContext, TemplateValue};
use folio_core::model::{Block, Document, Inline, MetaValue};
use std::cell::RefCell;
use std::collections::BTreeMap;

const REPORT_CLASSES: [&str; 4] = ["report", "scrreprt", "extreport", "ctexrep"];
const BOOK_CLASSES: [&str; 6] = [
    "book",
    "memoir",
    "scrbook",
    "extbook",
    "tufte-book",
    "ctexbook",
];

/// Languages that `babel` loads when they are first used.
const LOADED_ON_DEMAND: [&str; 40] = [
    "amharic",
    "ancientgreek",
    "arabic",
    "armenian",
    "assamese",
    "asturian",
    "bengali",
    "chinese",
    "chinese-hans",
    "chinese-hans-hk",
    "chinese-hant",
    "chinese-hant-hk",
    "chinese-hant-mo",
    "coptic",
    "divehi",
    "ethiopic",
    "gujarati",
    "hebrew",
    "indonesian",
    "japanese",
    "kannada",
    "khmer",
    "korean",
    "kurmanji",
    "lao",
    "lowersorbian",
    "malayalam",
    "marathi",
    "mongolian",
    "nko",
    "oriya",
    "persian",
    "polytonicgreek",
    "punjabi",
    "russian",
    "sanskrit",
    "syriac",
    "tamil",
    "telugu",
    "thai",
];
const MORE_LOADED_ON_DEMAND: [&str; 5] =
    ["tibetan", "turkmen", "ukrainian", "uppersorbian", "urdu"];

/// Whether `babel` takes this language from its own data files.
pub(crate) fn is_loaded_on_demand(name: &str) -> bool {
    is_one_of(name, &[&LOADED_ON_DEMAND, &MORE_LOADED_ON_DEMAND])
}

fn document_class(document: &Document, options: &FormatOptions) -> Option<String> {
    let variables = &options.template.variables;
    if let Some(class) = variables.text("documentclass") {
        return Some(class.render(None));
    }
    match document.metadata.get("documentclass") {
        Some(MetaValue::Inlines(inlines)) => Some(stringify(inlines)),
        _ => None,
    }
}

/// Make level-one headings chapters if the document class has them.
pub(crate) fn effective_options(document: &Document, options: &FormatOptions) -> FormatOptions {
    let mut options = options.clone();
    if matches!(
        options.top_level_division,
        None | Some(TopLevelDivision::Default)
    ) && document_class(document, &options)
        .is_some_and(|class| is_one_of(&class, &[&REPORT_CLASSES, &BOOK_CLASSES]))
    {
        options.top_level_division = Some(TopLevelDivision::Chapter);
    }
    options
}

fn is_one_of(class: &str, lists: &[&[&str]]) -> bool {
    lists.iter().any(|list| list.contains(&class))
}

pub(crate) fn define(
    variables: &mut TemplateContext,
    document: &Document,
    options: &FormatOptions,
    engine: &Engine,
) {
    let class = document_class(document, options);
    let is_beamer = engine.slides.is_some();
    let has_chapters = matches!(
        options.top_level_division,
        Some(TopLevelDivision::Chapter | TopLevelDivision::Part)
    ) || class
        .as_deref()
        .is_some_and(|class| is_one_of(class, &[&REPORT_CLASSES, &BOOK_CLASSES]));
    let has_frontmatter = match class.as_deref() {
        Some(class) => is_one_of(class, &[&BOOK_CLASSES]),
        None => has_chapters && !is_beamer,
    };
    let default_class = match (is_beamer, has_chapters) {
        (true, _) => "beamer",
        (false, true) => "book",
        (false, false) => "article",
    };
    variables.define("documentclass", default_class);
    variables.define("has-chapters", has_chapters);
    variables.define("has-frontmatter", has_frontmatter);
    let depth = options.toc_depth.saturating_sub(usize::from(has_chapters));
    variables.define("toc-depth", depth.to_string());
    variables.define("numbersections", options.number_sections);
    variables.define("lof", options.list_of_figures);
    variables.define("lot", options.list_of_tables);
    variables.define("beamer", is_beamer);
    if let Some(method) = options.cite_method {
        variables.define(method.package(), true);
    }
    variables.define("section-titles", true);

    let title = template::line_field(document, "title");
    // Commas separate the settings of hyperref.
    let title = engine.escaped(&stringify(&title)).replace(',', "{,}");
    variables.define("title-meta", title);
    let subtitle = template::line_field(document, "subtitle");
    variables.define("subtitle-meta", engine.escaped(&stringify(&subtitle)));
    let authors = template::authors(document)
        .iter()
        .map(|author| stringify(author))
        .collect::<Vec<_>>();
    variables.define("author-meta", engine.escaped(&authors.join("; ")));

    for (feature, name) in [
        (Feature::Cancel, "cancel"),
        (Feature::DeferredNotes, "deferred-notes"),
        (Feature::Graphics, "graphics"),
        (Feature::MultiRow, "multirow"),
        (Feature::References, "csl-refs"),
        (Feature::Strikeout, "strikeout"),
        (Feature::Subfigures, "subfigure"),
        (Feature::Tables, "tables"),
        (Feature::VerbatimInNote, "verbatim-in-note"),
        (Feature::ZeroWidthNonJoiner, "zero-width-non-joiner"),
    ] {
        variables.define(name, engine.uses(feature));
    }
    if engine.uses(Feature::Highlighting) {
        let palette = crate::highlight::looks::Palette::of(&options.syntax_highlighting);
        variables.define(
            "highlighting-macros",
            crate::highlight::preamble::latex(&palette),
        );
    }
    // Literate Haskell is set in an environment of the listings package.
    let literate = engine.uses(Feature::LiterateCode);
    variables.define("lhs", literate);
    variables.define(
        "listings",
        literate || options.syntax_highlighting == SyntaxHighlighting::Idiomatic,
    );
    define_languages(variables, document);
    define_page(variables);
    define_pdf_standard(variables);
}

/// Languages and directions, and other things that only the document tells.
fn define_languages(variables: &mut TemplateContext, document: &Document) {
    let attributes = RefCell::new(Vec::new());
    let mut has_svg = false;
    crate::xml_doc::walk_blocks(
        &document.blocks,
        &mut |block| {
            if let Block::Div(attr, _) = block {
                attributes.borrow_mut().push(attr);
            }
        },
        &mut |inline| match inline {
            Inline::Span(attr, _) => attributes.borrow_mut().push(attr),
            Inline::Image(_, _, target) => has_svg |= is_svg(&target.url),
            _ => {}
        },
    );
    let mut languages: Vec<&str> = Vec::new();
    let mut has_direction = false;
    for attr in attributes.into_inner() {
        if let Some(language) = attribute(attr, "lang").filter(|tag| is_language(tag)) {
            languages.push(language);
        }
        has_direction |= attribute(attr, "dir").is_some();
    }
    variables.define("svg", has_svg);
    if has_direction {
        variables.define("dir", "ltr");
    }
    if !languages.is_empty() {
        variables.define("lang", "en");
    }
    let main = variables
        .text("lang")
        // The value is escaped text, in which `_` has a backslash.
        .and_then(|language| babel_name(&language.render(None).replace('\\', "")));
    let mut others: Vec<&str> = Vec::new();
    for name in languages.into_iter().filter_map(babel_name) {
        if Some(name) != main && !is_loaded_on_demand(name) && !others.contains(&name) {
            others.push(name);
        }
    }
    if let Some(name) = main {
        variables.define("babel-lang", name);
        if is_loaded_on_demand(name) {
            variables.define("babeloptions", "provide=*");
        }
    }
    variables.define("babel-otherlangs", others);
}

/// Whether the tag starts with something that can be a language.
fn is_language(tag: &str) -> bool {
    let primary = tag.split(['-', '_']).next().unwrap_or_default();
    (2..=8).contains(&primary.len()) && primary.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn define_page(variables: &mut TemplateContext) {
    if let Some(size) = variables.text("papersize").map(|size| size.render(None))
        && let Some(number) = size.strip_prefix(['A', 'B', 'a', 'b'])
        && !number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit())
    {
        variables.insert("papersize", size.to_lowercase());
    }
    let margins = [
        ("lmargin", "margin-left"),
        ("rmargin", "margin-right"),
        ("tmargin", "margin-top"),
        ("bmargin", "margin-bottom"),
    ]
    .into_iter()
    .filter_map(|(key, name)| {
        let value = variables.text(name)?;
        Some(format!("{key}={}", value.render(None)))
    })
    .collect::<Vec<_>>();
    if !margins.is_empty() {
        variables.define("geometry", margins.join(","));
    }
    if [
        "linkcolor",
        "urlcolor",
        "citecolor",
        "toccolor",
        "filecolor",
    ]
    .iter()
    .any(|name| variables.value(name).is_some())
    {
        variables.define("colorlinks", true);
    }
}

/// Split the standards into the keys of `\DocumentMetadata`.
fn define_pdf_standard(variables: &mut TemplateContext) {
    const STANDARDS: [&str; 16] = [
        "a-1b", "a-2a", "a-2b", "a-2u", "a-3a", "a-3b", "a-3u", "a-4", "a-4e", "a-4f", "ua-1",
        "ua-2", "x-4", "x-4p", "x-6", "x-6p",
    ];
    const VERSIONS: [&str; 5] = ["1.4", "1.5", "1.6", "1.7", "2.0"];
    let requested = variables
        .texts("pdfstandard")
        .iter()
        .map(|name| name.render(None).to_lowercase())
        .collect::<Vec<_>>();
    let standards = requested
        .iter()
        .filter(|name| STANDARDS.contains(&name.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    let version = requested
        .iter()
        .find(|name| VERSIONS.contains(&name.as_str()))
        .map(String::as_str)
        .or_else(|| {
            standards.iter().find_map(|name| match name.as_bytes() {
                [b'a', b'-', b'1', ..] => Some("1.4"),
                [b'a', b'-', b'2' | b'3', ..] => Some("1.7"),
                _ => None,
            })
        });
    if standards.is_empty() && version.is_none() {
        return;
    }
    let mut fields = BTreeMap::new();
    if let Some(version) = version {
        fields.insert("version".to_owned(), version.into());
    }
    if standards
        .iter()
        .any(|name| name.starts_with("ua-") || matches!(name.as_str(), "a-2a" | "a-3a"))
    {
        fields.insert("tagging".to_owned(), true.into());
    }
    if !standards.is_empty() {
        fields.insert("standards".to_owned(), standards.into());
    }
    variables.insert("pdfstandard", TemplateValue::Map(fields));
}
