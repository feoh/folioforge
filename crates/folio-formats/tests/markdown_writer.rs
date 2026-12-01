use folio_core::model::{Block, Document, Inline};
use folio_formats::md::writer::MarkdownWriter;
use folio_formats::registry::{BufferedOutput, FormatOptions, Writer};
use folio_formats::{ConversionContext, ResourceOptions};

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

#[test]
fn all_five_profiles_render_the_shared_basic_subset() {
    let mut document = Document::empty();
    document.blocks = vec![
        Block::Header(
            2,
            folio_core::model::Attr::empty(),
            vec![Inline::Str("Release checklist".into())],
        ),
        Block::Para(vec![Inline::Str("Ready to ship.".into())]),
    ];
    let expected = b"## Release checklist\n\nReady to ship.\n";
    for format in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        let writer = MarkdownWriter::new(format).expect("known profile");
        let mut output = BufferedOutput::default();
        writer
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap_or_else(|error| panic!("{format}: {error}"));
        assert_eq!(output.main, expected, "writer profile {format}");
    }
    assert!(MarkdownWriter::new("gfm").is_none());
}

#[test]
fn simple_bullet_lists_render_across_all_profiles() {
    let mut document = Document::empty();
    document.blocks.push(Block::BulletList(vec![
        vec![Block::Plain(vec![Inline::Str("First".into())])],
        vec![Block::Plain(vec![Inline::Str("Second".into())])],
    ]));
    for format in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, b"- First\n- Second\n", "{format}");
    }
}

#[test]
fn markdown_writer_rejects_unimplemented_shapes_instead_of_dropping_them() {
    let mut document = Document::empty();
    document.blocks.push(Block::HorizontalRule);
    document.blocks.push(Block::RawBlock(
        "latex".into(),
        "\\begin{center}notice\\end{center}".into(),
    ));
    let mut output = BufferedOutput::default();
    let error = MarkdownWriter::new("markdown")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap_err();
    assert!(error.to_string().contains("unsupported block constructor"));
    assert!(output.main.is_empty());
}

#[test]
fn fenced_divs_and_html_div_profiles_follow_the_pinned_probe() {
    let inner = Block::Div(
        folio_core::model::Attr {
            identifier: String::new(),
            classes: vec!["notice-body".into()],
            key_values: Vec::new(),
        },
        vec![Block::Para(vec![Inline::Str(
            "Read before deploying.".into(),
        )])],
    );
    let document = {
        let mut document = Document::empty();
        document.blocks.push(Block::Div(
            folio_core::model::Attr {
                identifier: String::new(),
                classes: vec!["notice".into()],
                key_values: Vec::new(),
            },
            vec![inner],
        ));
        document
    };
    let expected = [
        (
            "markdown",
            ":::: notice\n::: notice-body\nRead before deploying.\n:::\n::::\n",
        ),
        (
            "markdown_mmd",
            "<div class=\"notice\" markdown=\"1\">\n\n<div class=\"notice-body\" markdown=\"1\">\n\nRead before deploying.\n\n</div>\n\n</div>\n",
        ),
        (
            "markdown_phpextra",
            "<div class=\"notice\" markdown=\"1\">\n\n<div class=\"notice-body\" markdown=\"1\">\n\nRead before deploying.\n\n</div>\n\n</div>\n",
        ),
        ("markdown_strict", "Read before deploying.\n"),
        ("markdown_github", "Read before deploying.\n"),
    ];
    for (format, expected) in expected {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, expected.as_bytes(), "{format}");
    }
}

#[test]
fn raw_html_blocks_match_all_five_pinned_profiles() {
    let mut document = Document::empty();
    document.blocks.push(Block::RawBlock(
        "html".into(),
        "<aside>notice</aside>".into(),
    ));
    for format in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, b"<aside>notice</aside>\n", "{format}");
    }
}

#[test]
fn excessive_block_nesting_fails_with_a_bounded_error() {
    let mut document = Document::empty();
    let mut block = Block::Para(vec![Inline::Str("deep".into())]);
    for _ in 0..514 {
        block = Block::BlockQuote(vec![block]);
    }
    document.blocks.push(block);
    let mut output = BufferedOutput::default();
    let error = MarkdownWriter::new("markdown")
        .unwrap()
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .unwrap_err();
    assert!(error.to_string().contains("nesting exceeds"));
}

#[test]
fn footnotes_use_profile_specific_references_and_definitions() {
    let mut document = Document::empty();
    document.blocks.push(Block::Para(vec![
        Inline::Str("See".into()),
        Inline::Space,
        Inline::Note(vec![Block::Para(vec![Inline::Str("the source.".into())])]),
    ]));

    for (format, expected) in [
        ("markdown", "See [^1]\n\n[^1]: the source.\n"),
        ("markdown_mmd", "See [^1]\n\n[^1]: the source.\n"),
        ("markdown_phpextra", "See [^1]\n\n[^1]: the source.\n"),
        ("markdown_github", "See [^1]\n\n[^1]: the source.\n"),
        ("markdown_strict", "See [1]\n\n[1] the source.\n"),
    ] {
        let mut output = BufferedOutput::default();
        MarkdownWriter::new(format)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, expected.as_bytes(), "{format}");
    }
}

#[test]
fn standalone_output_is_rejected_until_profile_templates_are_implemented() {
    let mut document = Document::empty();
    document.metadata.insert(
        "title".into(),
        folio_core::model::MetaValue::String("A title".into()),
    );
    let mut output = BufferedOutput::default();
    let error = MarkdownWriter::new("markdown_mmd")
        .unwrap()
        .write(
            &document,
            &FormatOptions {
                standalone: true,
                ..Default::default()
            },
            &mut context(),
            &mut output,
        )
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("standalone document output is not implemented")
    );
}
