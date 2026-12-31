use folio_core::model::{
    Alignment, Attr, Block, Cell, Document, Inline, Row, Table, TableBody, TableFoot, TableHead,
    Target,
};
use folio_core::resource::ConversionContext;
use folio_formats::registry::{
    BufferedOutput, Direction, FormatOptions, FormatRegistry, MathMethod, SyntaxHighlighting,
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
fn html_math_uses_mathml_and_preserves_unsupported_tex() {
    let mut doc = Document::empty();
    doc.blocks.push(Block::Para(vec![Inline::Math(
        folio_core::model::MathType::InlineMath,
        r"\frac{a}{b} + \alpha".into(),
    )]));
    doc.blocks.push(Block::Para(vec![Inline::Math(
        folio_core::model::MathType::DisplayMath,
        r"x^2".into(),
    )]));
    doc.blocks.push(Block::Para(vec![Inline::Math(
        folio_core::model::MathType::InlineMath,
        r"\unsupportedcommand{x}".into(),
    )]));

    let html = render("html5", &doc, false);
    assert!(
        html.contains("<math display=\"inline\" xmlns=\"http://www.w3.org/1998/Math/MathML\">")
    );
    assert!(html.contains("<mfrac>"));
    assert!(html.contains("<mi>α</mi>"));
    assert!(html.contains("display=\"block\""));
    assert!(html.contains("class=\"math inline\">$\\unsupportedcommand{x}$</span>"));
}

#[test]
fn html_math_matches_pinned_pandoc_314_mathml_probes() {
    let mut document = Document::empty();
    for source in [
        r"\frac{a}{b}",
        r"x^2",
        r"\alpha",
        r"\begin{matrix}a&b\\c&d\end{matrix}",
    ] {
        document.blocks.push(Block::Para(vec![Inline::Math(
            folio_core::model::MathType::InlineMath,
            source.into(),
        )]));
    }
    let expected = concat!(
        "<p><math display=\"inline\" xmlns=\"http://www.w3.org/1998/Math/MathML\"><semantics><mfrac><mi>a</mi><mi>b</mi></mfrac><annotation encoding=\"application/x-tex\">\\frac{a}{b}</annotation></semantics></math></p>\n",
        "<p><math display=\"inline\" xmlns=\"http://www.w3.org/1998/Math/MathML\"><semantics><msup><mi>x</mi><mn>2</mn></msup><annotation encoding=\"application/x-tex\">x^2</annotation></semantics></math></p>\n",
        "<p><math display=\"inline\" xmlns=\"http://www.w3.org/1998/Math/MathML\"><semantics><mi>α</mi><annotation encoding=\"application/x-tex\">\\alpha</annotation></semantics></math></p>\n",
        "<p><math display=\"inline\" xmlns=\"http://www.w3.org/1998/Math/MathML\"><semantics><mtable><mtr><mtd columnalign=\"center\" style=\"text-align: center\"><mi>a</mi></mtd><mtd columnalign=\"center\" style=\"text-align: center\"><mi>b</mi></mtd></mtr><mtr><mtd columnalign=\"center\" style=\"text-align: center\"><mi>c</mi></mtd><mtd columnalign=\"center\" style=\"text-align: center\"><mi>d</mi></mtd></mtr></mtable><annotation encoding=\"application/x-tex\">\\begin{matrix}a&amp;b\\\\c&amp;d\\end{matrix}</annotation></semantics></math></p>\n"
    );
    assert_eq!(render("html5", &document, false), expected);
}

#[test]
fn html_math_fallback_emits_a_conversion_warning() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![Inline::Math(
        folio_core::model::MathType::InlineMath,
        r"\unknowncommand{x}".into(),
    )]));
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
        .writer("html5")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context,
            &mut output,
        )
        .unwrap();
    let warnings = context.take_warnings();
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0].code,
        folio_core::model::DiagnosticCode::MathConversionFallback
    );
    assert!(warnings[0].message.contains("rendering as TeX"));
    let cause = warnings[0].cause.as_deref().unwrap();
    let shown = "\\unknowncommand{x}\n               ^\n\
                 unexpected control sequence \\unknowncommand\nexpecting ";
    assert!(cause.starts_with(shown), "{cause}");
}

#[test]
fn html_webtex_unsupported_tex_does_not_emit_a_mathml_fallback_warning() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![Inline::Math(
        folio_core::model::MathType::InlineMath,
        r"\unknowncommand{x}".into(),
    )]));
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
        .writer("html5")
        .unwrap()
        .write(
            &document,
            &FormatOptions {
                math_method: Some(MathMethod::WebTeX {
                    url: "https://latex.codecogs.com/png.latex?".into(),
                }),
                ..FormatOptions::default()
            },
            &mut context,
            &mut output,
        )
        .unwrap();
    let html = String::from_utf8(output.main).unwrap();
    assert!(html.contains("<img style=\"vertical-align:middle\""));
    assert!(html.contains("unknowncommand"));
    assert!(context.take_warnings().is_empty());
}

#[test]
fn html_math_round_trips_through_its_tex_annotation() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![Inline::Math(
        folio_core::model::MathType::InlineMath,
        r"\frac{a}{b} + \alpha".into(),
    )]));
    document.blocks.push(Block::Para(vec![Inline::Math(
        folio_core::model::MathType::DisplayMath,
        "x^2".into(),
    )]));
    let html = render("html5", &document, false);

    let registry = FormatRegistry::builtins();
    let cwd = std::env::current_dir().unwrap();
    let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
        input_base: cwd,
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let reparsed = registry
        .reader("html")
        .unwrap()
        .read(html.as_bytes(), &FormatOptions::default(), &mut context)
        .unwrap();
    assert_eq!(reparsed.blocks, document.blocks);
}

#[test]
fn html_reader_recovers_basic_mathml_without_a_tex_annotation() {
    let registry = FormatRegistry::builtins();
    let cwd = std::env::current_dir().unwrap();
    let mut context = ConversionContext::new(folio_core::resource::ResourceOptions {
        input_base: cwd,
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let document = registry
        .reader("html")
        .unwrap()
        .read(
            b"<p><math display=\"block\"><mrow><mfrac><mi>a</mi><mi>b</mi></mfrac><mo>+</mo><msup><mi>x</mi><mn>2</mn></msup><mo>+</mo><mi>&#x3B1;</mi><mo>+</mo><mtable><mtr><mtd><mi>a</mi></mtd><mtd><mi>b</mi></mtd></mtr><mtr><mtd><mi>c</mi></mtd><mtd><mi>d</mi></mtd></mtr></mtable></mrow></math></p>",
            &FormatOptions::default(),
            &mut context,
        )
        .unwrap();
    assert_eq!(
        document.blocks,
        vec![Block::Para(vec![Inline::Math(
            folio_core::model::MathType::DisplayMath,
            "\\frac{a}{b} + x^{2} + \\alpha + \\begin{matrix}\na & b \\\\\nc & d\n\\end{matrix}"
                .into(),
        )])]
    );

    let unsupported = registry
        .reader("html")
        .unwrap()
        .read(
            b"<p><math><mrow><mi>x</mi><unknown>y</unknown></mrow></math></p>",
            &FormatOptions::default(),
            &mut context,
        )
        .unwrap();
    assert_eq!(
        unsupported.blocks,
        vec![Block::Para(vec![Inline::Span(
            Attr {
                classes: vec!["math".into()],
                ..Attr::empty()
            },
            vec![Inline::Str("xy".into())],
        )])]
    );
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
    assert!(unknown_html.contains(">print(&#39;hello&#39;)</span>"));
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
    assert!(standalone.contains("code span.kw { font-weight: bold; } /* Keyword */"));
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
            .contains("<figure>\n<p>body</p>\n<figcaption>Caption</figcaption>\n</figure>")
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
fn html_standalone_toc_matches_pinned_pandoc_shape_and_depth() {
    let mut document = Document::empty();
    document.blocks.extend([
        Block::Header(
            1,
            Attr {
                identifier: "first".into(),
                ..Attr::empty()
            },
            vec![Inline::Str("First".into())],
        ),
        Block::Header(
            2,
            Attr {
                identifier: "second".into(),
                ..Attr::empty()
            },
            vec![Inline::Str("Second".into())],
        ),
        Block::Header(
            3,
            Attr {
                identifier: "third".into(),
                ..Attr::empty()
            },
            vec![Inline::Str("Third".into())],
        ),
        Block::Header(
            4,
            Attr {
                identifier: "fourth".into(),
                ..Attr::empty()
            },
            vec![Inline::Str("Fourth".into())],
        ),
    ]);
    let options = FormatOptions {
        standalone: true,
        table_of_contents: true,
        ..FormatOptions::default()
    };
    let html = render_with_options("html5", &document, options.clone());
    assert!(
        html.contains("<nav id=\"TOC\" role=\"doc-toc\">\n<ul>\n<li><a href=\"#first\" id=\"toc-first\">First</a>\n<ul>\n<li><a href=\"#second\" id=\"toc-second\">Second</a>\n<ul>\n<li><a href=\"#third\" id=\"toc-third\">Third</a></li>\n</ul></li>\n</ul></li>\n</ul>\n</nav>"),
        "actual HTML: {html}"
    );
    assert!(html.find("href=\"#first\"").unwrap() < html.find("href=\"#second\"").unwrap());
    assert!(html.find("href=\"#second\"").unwrap() < html.find("href=\"#third\"").unwrap());
    assert!(html.contains("<h4 id=\"fourth\">Fourth</h4>"));
    assert!(!html.contains("href=\"#fourth\""));

    let depth_two = render_with_options(
        "html5",
        &document,
        FormatOptions {
            toc_depth: 2,
            ..options
        },
    );
    assert!(depth_two.contains("href=\"#first\""));
    assert!(depth_two.contains("href=\"#second\""));
    assert!(!depth_two.contains("href=\"#third\""));
    assert!(!depth_two.contains("href=\"#fourth\""));

    let html4 = render_with_options(
        "html4",
        &document,
        FormatOptions {
            standalone: true,
            table_of_contents: true,
            ..FormatOptions::default()
        },
    );
    assert!(
        html4.contains(
            "<div id=\"TOC\">\n<ul>\n<li><a href=\"#first\" id=\"toc-first\">First</a>\n<ul>\n<li><a href=\"#second\" id=\"toc-second\">Second</a>\n<ul>\n<li><a href=\"#third\" id=\"toc-third\">Third</a></li>\n</ul></li>\n</ul></li>\n</ul>\n</div>"
        ),
        "actual HTML4: {html4}"
    );
    assert!(!html4.contains("<nav"));
    assert!(html4.contains("<h4 id=\"fourth\">Fourth</h4>"));
}

#[test]
fn html_toc_is_standalone_only_and_does_not_mutate_or_change_other_writers() {
    let mut document = Document::empty();
    document.api_version = vec![1, 23, 1, 2];
    document.blocks.push(Block::Header(
        1,
        Attr {
            identifier: "section".into(),
            ..Attr::empty()
        },
        vec![Inline::Str("Section".into())],
    ));
    let original = document.clone();
    let fragment_without = render("html5", &document, false);
    let fragment_with = render_with_options(
        "html5",
        &document,
        FormatOptions {
            table_of_contents: true,
            ..FormatOptions::default()
        },
    );
    let html4_fragment_with = render_with_options(
        "html4",
        &document,
        FormatOptions {
            table_of_contents: true,
            ..FormatOptions::default()
        },
    );
    assert_eq!(fragment_with, fragment_without);
    assert_eq!(html4_fragment_with, render("html4", &document, false));

    let json_without = render("json", &document, false);
    let toc_options = FormatOptions {
        standalone: true,
        table_of_contents: true,
        ..FormatOptions::default()
    };
    let _html_with_toc = render_with_options("html5", &document, toc_options.clone());
    let json_with_toc = render_with_options(
        "json",
        &document,
        FormatOptions {
            table_of_contents: true,
            ..FormatOptions::default()
        },
    );
    assert_eq!(json_with_toc, json_without);
    assert_eq!(document, original);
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
        columns: vec![folio_core::model::ColumnSpec {
            alignment: Alignment::Default,
            width: None,
        }],
        head: TableHead {
            attr: Attr::empty(),
            rows: vec![],
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: vec![],
            body_rows: vec![
                Row {
                    attr: Attr::empty(),
                    cells: vec![Cell {
                        attr: Attr::empty(),
                        alignment: Alignment::Default,
                        row_span: 2,
                        column_span: 1,
                        blocks: vec![Block::Plain(vec![Inline::Str("merged".into())])],
                    }],
                },
                Row {
                    attr: Attr::empty(),
                    cells: vec![],
                },
            ],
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
