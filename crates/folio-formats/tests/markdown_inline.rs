use folio_core::model::{Attr, Block, CitationMode, Inline, MathType, QuoteType, Target};
use folio_formats::markdown::{MarkdownOptions, parse};
use folio_formats::registry::ExtensionOverride;

fn para(source: &str, options: &MarkdownOptions) -> Vec<Inline> {
    let parsed = parse(source, options).unwrap();
    match parsed.document.blocks.into_iter().next().unwrap() {
        Block::Para(inlines) | Block::Plain(inlines) => inlines,
        block => panic!("expected paragraph, got {block:?}"),
    }
}

#[test]
fn parses_nested_emphasis_links_and_code_spans() {
    let parsed = para(
        "A *nested [link](https://example.test \"title\")* and **strong** with `` `code` ``.",
        &MarkdownOptions::default(),
    );
    assert_eq!(
        parsed,
        vec![
            Inline::Str("A".into()),
            Inline::Space,
            Inline::Emph(vec![
                Inline::Str("nested".into()),
                Inline::Space,
                Inline::Link(
                    Attr::empty(),
                    vec![Inline::Str("link".into())],
                    Target {
                        url: "https://example.test".into(),
                        title: "title".into(),
                    },
                ),
            ]),
            Inline::Space,
            Inline::Str("and".into()),
            Inline::Space,
            Inline::Strong(vec![Inline::Str("strong".into())]),
            Inline::Space,
            Inline::Str("with".into()),
            Inline::Space,
            Inline::Code(Attr::empty(), "`code`".into()),
            Inline::Str(".".into()),
        ]
    );
}

#[test]
fn code_span_closers_must_match_the_opening_delimiter_run() {
    assert_eq!(
        para("`code with `` inside`", &MarkdownOptions::default()),
        vec![Inline::Code(Attr::empty(), "code with `` inside".into())]
    );
}

#[test]
fn resolves_reference_links_and_notes_after_collecting_definitions() {
    let parsed = parse(
        "See [the link][REF] and note[^n].\n\n[ref]: /resource \"label\"\n[^n]: footnote **body**\n",
        &MarkdownOptions::default(),
    )
    .unwrap();
    let Block::Para(inlines) = &parsed.document.blocks[0] else {
        panic!("expected paragraph");
    };
    assert!(inlines.iter().any(|inline| matches!(
        inline,
        Inline::Link(_, label, target)
            if label == &vec![Inline::Str("the".into()), Inline::Space, Inline::Str("link".into())]
                && target.url == "/resource"
                && target.title == "label"
    )));
    assert!(inlines.iter().any(|inline| matches!(
        inline,
        Inline::Note(blocks)
            if blocks == &vec![Block::Para(vec![
                Inline::Str("footnote".into()),
                Inline::Space,
                Inline::Strong(vec![Inline::Str("body".into())]),
            ])]
    )));
    assert!(parsed.deferred.links.contains_key("ref"));
    assert!(parsed.deferred.footnotes.contains_key("n"));
}

#[test]
fn extension_state_controls_smart_punctuation_math_and_strikeout() {
    let defaults = para(
        "\"smart\" -- dash ... *okay* ~~gone~~ $x+y$",
        &MarkdownOptions::default(),
    );
    assert!(defaults.contains(&Inline::Quoted(
        QuoteType::DoubleQuote,
        vec![Inline::Str("smart".into())]
    )));
    assert!(
        defaults.contains(&Inline::Str("—".into())) || defaults.contains(&Inline::Str("–".into()))
    );
    assert!(defaults.contains(&Inline::Math(MathType::InlineMath, "x+y".into())));
    assert!(defaults.contains(&Inline::Strikeout(vec![Inline::Str("gone".into())])));

    let options = MarkdownOptions::default()
        .apply_overrides(&[
            ExtensionOverride {
                name: "smart".into(),
                enabled: false,
            },
            ExtensionOverride {
                name: "strikeout".into(),
                enabled: false,
            },
            ExtensionOverride {
                name: "tex_math_dollars".into(),
                enabled: false,
            },
        ])
        .unwrap();
    let disabled = para("\"smart\" ~~gone~~ $x+y$", &options);
    assert!(
        !disabled
            .iter()
            .any(|inline| matches!(inline, Inline::Quoted(..)))
    );
    assert!(
        !disabled
            .iter()
            .any(|inline| matches!(inline, Inline::Strikeout(..)))
    );
    assert!(
        !disabled
            .iter()
            .any(|inline| matches!(inline, Inline::Math(..)))
    );
}

#[test]
fn parses_citations_spans_attributes_and_raw_html() {
    let parsed = para(
        "[@doe, p. 12] [styled]{#id .class key=\"value with spaces\"} <b>raw</b>",
        &MarkdownOptions::default(),
    );
    assert!(parsed.iter().any(|inline| matches!(
        inline,
        Inline::Cite(citations, _)
            if citations.len() == 1
                && citations[0].id == "doe"
                && citations[0].mode == CitationMode::NormalCitation
                && citations[0].suffix == vec![Inline::Str(",".into()), Inline::Space, Inline::Str("p.\u{00a0}12".into())]
    )));
    assert!(parsed.iter().any(|inline| matches!(
        inline,
        Inline::Span(attr, children)
            if attr.identifier == "id"
                && attr.classes == vec!["class"]
                && attr.key_values == vec![("key".into(), "value with spaces".into())]
                && children == &vec![Inline::Str("styled".into())]
    )));
    assert!(parsed.contains(&Inline::RawInline("html".into(), "<b>".into())));
    assert!(parsed.contains(&Inline::RawInline("html".into(), "</b>".into())));
}

#[test]
fn intraword_underscore_behavior_is_extension_gated() {
    let source = "Words_with_underscores";
    assert_eq!(
        para(source, &MarkdownOptions::default()),
        vec![Inline::Str(source.into())]
    );
    let options = MarkdownOptions::default()
        .apply_overrides(&[ExtensionOverride {
            name: "intraword_underscores".into(),
            enabled: false,
        }])
        .unwrap();
    assert_eq!(
        para(source, &options),
        vec![
            Inline::Str("Words".into()),
            Inline::Emph(vec![Inline::Str("with".into())]),
            Inline::Str("underscores".into()),
        ]
    );
}

#[test]
fn citation_note_numbers_advance_by_citation_group() {
    let inlines = para(
        "[@first] and [@second; @third]",
        &MarkdownOptions::default(),
    );
    let mut note_numbers = inlines
        .iter()
        .filter_map(|inline| match inline {
            Inline::Cite(citations, _) => Some(
                citations
                    .iter()
                    .map(|citation| citation.note_number)
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten();
    assert_eq!(note_numbers.next(), Some(1));
    assert_eq!(note_numbers.next(), Some(2));
    assert_eq!(note_numbers.next(), Some(2));
}

#[test]
fn an_example_label_in_an_inline_note_adds_no_note_number() {
    for note in ["See @k0", "@k0 @k0", "See @k0 and *@k0*"] {
        let source = format!("Text^[{note}].\n\n@k0.\n\n[@k4]");
        let parsed = parse(&source, &MarkdownOptions::default()).unwrap();
        let Some(Block::Para(last)) = parsed.document.blocks.last() else {
            panic!("expected paragraph");
        };
        let Inline::Cite(citations, _) = &last[0] else {
            panic!("expected citation, got {last:?}");
        };
        assert_eq!(citations[0].note_number, 2, "{note}");
    }
}

#[test]
fn heading_identifiers_are_generated_from_parsed_inline_text() {
    let parsed = parse(
        "# [Hello](https://example.test) *World*\n",
        &MarkdownOptions::default(),
    )
    .unwrap();
    assert!(matches!(
        &parsed.document.blocks[0],
        Block::Header(1, attr, _) if attr.identifier == "hello-world"
    ));
}

#[test]
fn note_references_inside_notes_stay_text() {
    let parsed = parse("See[^a].\n\n[^a]: again[^a]\n", &MarkdownOptions::default()).unwrap();
    assert_eq!(
        parsed.document.blocks,
        vec![Block::Para(vec![
            Inline::Str("See".into()),
            Inline::Note(vec![Block::Para(vec![Inline::Str("again[^a]".into())])]),
            Inline::Str(".".into()),
        ])]
    );
}

#[test]
fn hostile_inputs_finish_with_bounded_work() {
    let options = MarkdownOptions::default();
    for source in [
        "[".repeat(20_000),
        "[a](".repeat(5_000),
        "~~a ".repeat(5_000),
        "^a~b".repeat(5_000),
        "'a \"b ".repeat(5_000),
        "*a **b ".repeat(400),
        "`a``b```c ".repeat(3_000),
        "<span>".repeat(400),
        "<div>\n".repeat(400),
        "<!-- ".repeat(5_000),
        "$a ".repeat(10_000),
        "\\begin{a}".repeat(2_000),
        "- ".repeat(400),
        "> ".repeat(400),
        "::: a\n".repeat(400),
    ] {
        let _ = parse(&source, &options);
    }
    let deep = format!("{}x\n", "> ".repeat(5_000));
    assert!(
        parse(&deep, &options)
            .unwrap_err()
            .message
            .contains("nesting limit")
    );
}
