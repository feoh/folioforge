//! A formula that stays TeX is named in a warning, by the writers for which
//! Pandoc does so.
use folio_core::model::{Block, Document, Inline, MathType};
use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};

/// The writers that convert formulas, and so can fail to.
const CONVERTING: &str = "ansi chunkedhtml commonmark docbook docbook4 docbook5 docx dzslides epub \
    epub2 epub3 fodt html html4 html5 icml jats jats_archiving jats_articleauthoring \
    jats_publishing jira man markdown_github markdown_phpextra markdown_strict ms muse odt \
    opendocument plain pptx revealjs rtf s5 slideous slidy typst";

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap()
}

#[test]
fn writers_name_each_formula_they_leave_as_tex_once() {
    let registry = FormatRegistry::builtins();
    let source = include_bytes!("compat/options/unconverted-math.json");
    let document = registry
        .reader("json")
        .unwrap()
        .read(source, &FormatOptions::default(), &mut context())
        .unwrap();
    let converting = CONVERTING.split_whitespace().collect::<Vec<_>>();
    let writers = include_str!("registered-writers.txt").split_whitespace();
    // PDF output needs an engine.
    for name in writers.filter(|name| *name != "pdf") {
        for standalone in [false, true] {
            let options = FormatOptions {
                standalone,
                ..FormatOptions::default()
            };
            let mut context = context();
            registry
                .writer(name)
                .unwrap()
                .write(
                    &document,
                    &options,
                    &mut context,
                    &mut BufferedOutput::default(),
                )
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let warnings = context.take_warnings();
            let times_named = |formula: &str| {
                let message = format!("Could not convert TeX math {formula}, rendering as TeX");
                warnings
                    .iter()
                    .filter(|warning| warning.message == message)
                    .count()
            };
            let expected = usize::from(converting.contains(&name));
            for formula in [r"\known", r"\footnoted{n}", r"\displayed{d}"] {
                assert_eq!(
                    times_named(formula),
                    expected,
                    "{name}, {formula}: {warnings:?}"
                );
            }
            if standalone {
                let title = r"\heading{t}";
                assert_eq!(times_named(title), expected, "{name}, title: {warnings:?}");
            }
            assert_eq!(times_named("x + y"), 0, "{name}: {warnings:?}");
        }
    }
}

/// The messages are those of Pandoc 3.14.
#[test]
fn a_mistake_in_a_formula_is_shown_as_pandoc_shows_it() {
    let mistakes: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("compat/options/formula-mistakes.json")).unwrap();
    let registry = FormatRegistry::builtins();
    for mistake in &mistakes {
        let formula = mistake["formula"].as_str().unwrap();
        let blocks = vec![Block::Plain(vec![Inline::Math(
            MathType::InlineMath,
            formula.to_owned(),
        )])];
        let mut document = Document::empty();
        document.blocks = blocks;
        let mut context = context();
        registry
            .writer("html")
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context,
                &mut BufferedOutput::default(),
            )
            .unwrap();
        let warnings = context.take_warnings();
        let message = warnings
            .first()
            .and_then(|warning| warning.cause.as_deref());
        assert_eq!(message, mistake["message"].as_str(), "{formula}");
    }
}

/// Pandoc takes no definition in the formulas of a text and keeps the source.
#[test]
fn a_formula_with_a_macro_defined_in_its_text_keeps_every_word() {
    let registry = FormatRegistry::builtins();
    for formula in [
        r"\text{$\newcommand{\a}{xyz}\a$ tail}",
        r"\text{$\newcommand{\a}{xyz}\a$ mid $b$ tail}",
        r"\text{$\newcommand{\a}{xyz}\a$ and $\a$ end}",
    ] {
        let mut document = Document::empty();
        document.blocks = vec![Block::Plain(vec![Inline::Math(
            MathType::InlineMath,
            formula.to_owned(),
        )])];
        let mut output = BufferedOutput::default();
        registry
            .writer("html")
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        let html = String::from_utf8(output.main).unwrap();
        let words: Vec<_> = html.split_whitespace().collect();
        assert!(words.join(" ").contains(formula), "{html}");
    }
}
