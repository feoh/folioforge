use folio_core::model::{
    Alignment, Attr, Block, Cell, Document, Inline, Row, Table, TableBody, TableFoot, TableHead,
    Target,
};
use folio_core::resource::ConversionContext;
use folio_formats::registry::{
    BufferedOutput, Direction, FormatOptions, FormatRegistry, SyntaxHighlighting,
};

fn render(format: &str, doc: &Document, standalone: bool) -> String {
    render_with_options(
        format,
        doc,
        FormatOptions {
            standalone,
            ..FormatOptions::default()
        },
    )
}

fn render_with_options(format: &str, doc: &Document, options: FormatOptions) -> String {
    let registry = FormatRegistry::builtins();
    let mut output = BufferedOutput::default();
    let cwd = std::env::current_dir().unwrap();
    let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
        input_base: cwd,
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    registry
        .writer(format)
        .unwrap()
        .write(doc, &options, &mut context, &mut output)
        .unwrap();
    String::from_utf8(output.main).unwrap()
}
#[test]
fn html_code_blocks_highlight_number_and_preserve_plain_fallbacks() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/highlighting/rust-numbered.json"))
            .unwrap();
    let html = render("html5", &document, false);
    let oracle = include_str!("compat/highlighting/rust-numbered.html");
    for expected in [
        "data-startFrom=\"12\"",
        "counter-reset: source-line 11;",
        "aria-label=\"12\"",
        "<span class=\"kw\">fn</span>",
        "<span class=\"dv\">42</span>",
        "<span class=\"pp\">println!</span>",
    ] {
        assert!(html.contains(expected), "missing {expected:?} in {html}");
        assert!(oracle.contains(expected), "oracle missing {expected:?}");
    }

    let unknown =
        folio_formats::json::decode(include_bytes!("compat/highlighting/unknown-language.json"))
            .unwrap();
    let unknown_html = render("html5", &unknown, false);
    assert!(unknown_html.contains("sourceCode numberSource unobtainium numberLines"));
    assert!(unknown_html.contains(">print('hello')</span>"));
    assert!(!unknown_html.contains("class=\"st\""));

    let plain = render_with_options(
        "html5",
        &document,
        FormatOptions {
            syntax_highlighting: SyntaxHighlighting::None,
            ..FormatOptions::default()
        },
    );
    assert!(plain.contains("<pre class=\"rust numberLines\" data-startFrom=\"12\">"));
    assert!(plain.contains("let answer = 42; // show token classes"));
    assert!(!plain.contains("class=\"kw\""));

    let standalone = render_with_options(
        "html5",
        &document,
        FormatOptions {
            standalone: true,
            syntax_highlighting: SyntaxHighlighting::Style("monochrome".into()),
            ..FormatOptions::default()
        },
    );
    assert!(standalone.contains(".sourceCode span{color:inherit}"));
}

#[test]
fn html_reader_and_writers_register_directionally_and_doctypes_are_distinct() {
    let registry = FormatRegistry::builtins();
    for f in ["html", "html4", "html5"] {
        assert!(registry.names(Direction::Output).contains(&f));
    }
    assert!(registry.canonical_name(Direction::Input, "html").is_some());
    assert!(registry.canonical_name(Direction::Input, "html4").is_none());
    assert!(registry.canonical_name(Direction::Input, "html5").is_none());
    let doc = Document::empty();
    assert!(render("html5", &doc, true).starts_with("<!DOCTYPE html>"));
    assert!(
        render("html4", &doc, true)
            .starts_with("<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\"")
    );
}
#[test]
fn html_tree_serialization_escapes_attributes_preserves_code_and_links_notes() {
    let mut doc = Document::empty();
    doc.blocks.push(Block::Para(vec![
        Inline::Strong(vec![Inline::Emph(vec![Inline::Str(
            "nested <text>".into(),
        )])]),
        Inline::Space,
        Inline::Code(Attr::empty(), "  a\n b  ".into()),
        Inline::Space,
        Inline::Link(
            Attr::empty(),
            vec![Inline::Str("go".into())],
            Target {
                url: "/x?a&b=\"c\"".into(),
                title: "t<&\"".into(),
            },
        ),
        Inline::Space,
        Inline::Note(vec![Block::Para(vec![Inline::Str("n".into())])]),
    ]));
    let html = render("html5", &doc, false);
    assert!(html.contains("<strong><em>nested &lt;text&gt;</em></strong>"));
    assert!(!html.contains("<pre><code>  a\n b  </code></pre>")); // inline code stays inline
    assert!(html.contains("<code>  a\n b  </code>"));
    assert!(html.contains("href=\"/x?a&amp;b=&quot;c&quot;\""));
    assert!(html.contains("id=\"fnref1\""));
    assert!(html.contains("href=\"#fnref1\""));

    let mut hostile = Document::empty();
    hostile.blocks.push(Block::Para(vec![Inline::Span(
        Attr {
            identifier: String::new(),
            classes: vec![],
            key_values: vec![("title\" onmouseover=\"alert(1)".into(), "unsafe".into())],
        },
        vec![Inline::Str("safe text".into())],
    )]));
    let html = render("html5", &hostile, false);
    assert!(!html.contains("onmouseover"));
    assert!(html.contains("safe text"));
}
#[test]
fn html4_and_html5_figures_tables_and_empty_input() {
    let doc = Document::empty();
    assert_eq!(render("html5", &doc, false), "\n");
    let mut d = Document::empty();
    d.blocks.push(Block::Figure(
        Attr::empty(),
        folio_core::model::Caption {
            short: None,
            long: vec![Block::Plain(vec![Inline::Str("Caption".into())])],
        },
        vec![Block::Para(vec![Inline::Str("body".into())])],
    ));
    assert!(
        render("html5", &d, false)
            .contains("<figure><p>body</p><figcaption>Caption</figcaption></figure>")
    );
    assert!(render("html4", &d, false).contains("class=\"float\""));
}

#[test]
fn html_writer_preserves_semantics_in_the_field_notes_fixture() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/html/writer/field-notes.json")).unwrap();
    let actual = render("html5", &document, false);
    let oracle = include_str!("compat/html/writer/field-notes.html");
    for expected in [
        "<h1",
        "A morning survey",
        "<em>three herons</em>",
        "href=\"https://example.org/observatory\"",
        "<blockquote>",
        "<table>",
        "Species",
        "<section id=\"footnotes\"",
        "class=\"footnote-back\"",
        "The count excludes birds heard but not seen.",
    ] {
        assert!(actual.contains(expected), "candidate missing {expected:?}");
        assert!(
            oracle.contains(expected),
            "Pandoc oracle missing {expected:?}"
        );
    }
}

#[test]
fn html_table_rowspan_and_unsupported_raw_construct() {
    let mut doc = Document::empty();
    doc.blocks.push(Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: folio_core::model::Caption {
            short: None,
            long: vec![],
        },
        columns: vec![],
        head: TableHead {
            attr: Attr::empty(),
            rows: vec![],
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: vec![],
            body_rows: vec![Row {
                attr: Attr::empty(),
                cells: vec![Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: 2,
                    column_span: 1,
                    blocks: vec![Block::Plain(vec![Inline::Str("merged".into())])],
                }],
            }],
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: vec![],
        },
    })));
    doc.blocks.push(Block::RawBlock(
        "latex".into(),
        "\\\u{005c}textbf{lost}".into(),
    ));
    let html = render("html5", &doc, false);
    assert!(html.contains("<td rowspan=\"2\">merged</td>"));
    assert!(!html.contains("textbf"));
}
