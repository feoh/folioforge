use folio_core::model::{Block, Document, Inline};
use folio_core::resource::ResourceOptions;
use folio_formats::ConversionContext;
use folio_formats::native::NativeWriter;
use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry, Writer};
use std::path::PathBuf;

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

fn render(source: &[u8]) -> Result<String, String> {
    let document = folio_formats::json::decode(source).unwrap();
    let mut output = BufferedOutput::default();
    NativeWriter
        .write(
            &document,
            &FormatOptions::default(),
            &mut context(),
            &mut output,
        )
        .map_err(|error| error.to_string())?;
    Ok(String::from_utf8(output.main).unwrap())
}

#[test]
fn native_candidate_matches_pandoc_314_constructor_probes() {
    for (input, expected) in [
        (
            include_bytes!("compat/native/writer/citation-probe.json").as_slice(),
            include_bytes!("compat/native/writer/citation-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/empty-probe.json").as_slice(),
            include_bytes!("compat/native/writer/empty-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/short-probe.json").as_slice(),
            include_bytes!("compat/native/writer/short-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/wrapped-probe.json").as_slice(),
            include_bytes!("compat/native/writer/wrapped-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/release-notes.json").as_slice(),
            include_bytes!("compat/native/writer/release-notes.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/bullet-probe.json").as_slice(),
            include_bytes!("compat/native/writer/bullet-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/bullet-list-two-item-probe.json").as_slice(),
            include_bytes!("compat/native/writer/bullet-list-two-item-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/bullet-list-three-item-probe.json").as_slice(),
            include_bytes!("compat/native/writer/bullet-list-three-item-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/unicode-control-probe.json").as_slice(),
            include_bytes!("compat/native/writer/unicode-control-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/string-escape-probe.json").as_slice(),
            include_bytes!("compat/native/writer/string-escape-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/nested-inline-probe.json").as_slice(),
            include_bytes!("compat/native/writer/nested-inline-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/nested-note-probe.json").as_slice(),
            include_bytes!("compat/native/writer/nested-note-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/link-probe.json").as_slice(),
            include_bytes!("compat/native/writer/link-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/span-probe.json").as_slice(),
            include_bytes!("compat/native/writer/span-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/image-probe.json").as_slice(),
            include_bytes!("compat/native/writer/image-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/quoted-probe.json").as_slice(),
            include_bytes!("compat/native/writer/quoted-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/inline-constructors-probe.json").as_slice(),
            include_bytes!("compat/native/writer/inline-constructors-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/div-probe.json").as_slice(),
            include_bytes!("compat/native/writer/div-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/break-probe.json").as_slice(),
            include_bytes!("compat/native/writer/break-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/math-probe.json").as_slice(),
            include_bytes!("compat/native/writer/math-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/raw-inline-probe.json").as_slice(),
            include_bytes!("compat/native/writer/raw-inline-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/line-block-probe.json").as_slice(),
            include_bytes!("compat/native/writer/line-block-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/metadata-probe.json").as_slice(),
            include_bytes!("compat/native/writer/metadata-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/header-probe.json").as_slice(),
            include_bytes!("compat/native/writer/header-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/table-caption-probe.json").as_slice(),
            include_bytes!("compat/native/writer/table-caption-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/table-short-caption-probe.json").as_slice(),
            include_bytes!("compat/native/writer/table-short-caption-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/table-empty-probe.json").as_slice(),
            include_bytes!("compat/native/writer/table-empty-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/table-footer-row-probe.json").as_slice(),
            include_bytes!("compat/native/writer/table-footer-row-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/table-one-column-probe.json").as_slice(),
            include_bytes!("compat/native/writer/table-one-column-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/table-two-column-probe.json").as_slice(),
            include_bytes!("compat/native/writer/table-two-column-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/table-multi-inline-cell-probe.json").as_slice(),
            include_bytes!("compat/native/writer/table-multi-inline-cell-probe.expected")
                .as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/table-short-note-cell-probe.json").as_slice(),
            include_bytes!("compat/native/writer/table-short-note-cell-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/table-attr-probe.json").as_slice(),
            include_bytes!("compat/native/writer/table-attr-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/table-two-body-row-probe.json").as_slice(),
            include_bytes!("compat/native/writer/table-two-body-row-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/table-two-header-row-probe.json").as_slice(),
            include_bytes!("compat/native/writer/table-two-header-row-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/raw-block-probe.json").as_slice(),
            include_bytes!("compat/native/writer/raw-block-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/raw-block-multiline-probe.json").as_slice(),
            include_bytes!("compat/native/writer/raw-block-multiline-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/block-quote-probe.json").as_slice(),
            include_bytes!("compat/native/writer/block-quote-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/block-quote-two-paragraph-probe.json").as_slice(),
            include_bytes!("compat/native/writer/block-quote-two-paragraph-probe.expected")
                .as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/ordered-list-probe.json").as_slice(),
            include_bytes!("compat/native/writer/ordered-list-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/ordered-list-two-item-probe.json").as_slice(),
            include_bytes!("compat/native/writer/ordered-list-two-item-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/ordered-list-three-item-probe.json").as_slice(),
            include_bytes!("compat/native/writer/ordered-list-three-item-probe.expected")
                .as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/ordered-list-variant-probe.json").as_slice(),
            include_bytes!("compat/native/writer/ordered-list-variant-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/code-block-attr-probe.json").as_slice(),
            include_bytes!("compat/native/writer/code-block-attr-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/code-block-multiline-probe.json").as_slice(),
            include_bytes!("compat/native/writer/code-block-multiline-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/definition-list-probe.json").as_slice(),
            include_bytes!("compat/native/writer/definition-list-probe.expected").as_slice(),
        ),
        (
            include_bytes!("compat/native/writer/definition-list-two-item-probe.json").as_slice(),
            include_bytes!("compat/native/writer/definition-list-two-item-probe.expected")
                .as_slice(),
        ),
    ] {
        let output = render(input).unwrap();
        assert_eq!(
            output.as_bytes(),
            expected,
            "input JSON: {}\nactual output:\n{}\nexpected output:\n{}",
            String::from_utf8_lossy(input),
            output,
            String::from_utf8_lossy(expected)
        );
    }
}

#[test]
fn native_writer_rejects_unverified_shapes_and_is_registered_output_only() {
    let mut nested = Inline::Str("bounded".to_owned());
    for _ in 0..600 {
        nested = Inline::Emph(vec![nested]);
    }
    let mut deeply_nested = Document::empty();
    deeply_nested.blocks.push(Block::Para(vec![nested]));
    let mut deep_output = BufferedOutput::default();
    let error = NativeWriter
        .write(
            &deeply_nested,
            &FormatOptions::default(),
            &mut context(),
            &mut deep_output,
        )
        .unwrap_err();
    assert!(error.message.contains("nesting limit exceeded"));

    let long = format!(
        r#"{{"pandoc-api-version":[1,23,1,2],"meta":{{}},"blocks":[{{"t":"Para","c":[{{"t":"Str","c":"{}"}}]}}]}}"#,
        "x".repeat(70)
    );
    let error = render(long.as_bytes()).unwrap_err();
    assert!(
        error.contains(
            "native: block constructor exceeds the verified one-line pretty-print layout"
        )
    );

    assert_eq!(
        render(include_bytes!(
            "compat/native/writer/header-full-attr-probe.json"
        ))
        .unwrap()
        .as_bytes(),
        include_bytes!("compat/native/writer/header-full-attr-probe.expected")
    );

    assert_eq!(
        render(include_bytes!(
            "compat/native/writer/div-full-attr-probe.json"
        ))
        .unwrap()
        .as_bytes(),
        include_bytes!("compat/native/writer/div-full-attr-probe.expected")
    );

    let captioned_table = include_bytes!("compat/latex/writer/captioned-tabular.json");
    assert!(
        render(captioned_table)
            .unwrap_err()
            .contains("native tables currently support")
    );

    let paragraph_inlines = include_bytes!("compat/native/writer/paragraph-inlines-probe.json");
    let error = render(paragraph_inlines).unwrap_err();
    assert!(
        error.contains(
            "native: block constructor exceeds the verified one-line pretty-print layout"
        )
    );

    let empty_document =
        folio_formats::json::decode(include_bytes!("compat/native/writer/empty-probe.json"))
            .unwrap();
    let mut standalone_output = BufferedOutput::default();
    let standalone_options = FormatOptions {
        standalone: true,
        ..FormatOptions::default()
    };
    NativeWriter
        .write(
            &empty_document,
            &standalone_options,
            &mut context(),
            &mut standalone_output,
        )
        .unwrap();
    assert_eq!(
        standalone_output.main,
        include_bytes!("compat/native/writer/empty-standalone.expected")
    );

    let empty_meta_paragraph_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-empty-meta-paragraph-probe.json"
    ))
    .unwrap();
    let mut empty_meta_paragraph_output = BufferedOutput::default();
    NativeWriter
        .write(
            &empty_meta_paragraph_document,
            &standalone_options,
            &mut context(),
            &mut empty_meta_paragraph_output,
        )
        .unwrap();
    assert_eq!(
        empty_meta_paragraph_output.main,
        include_bytes!("compat/native/writer/standalone-empty-meta-paragraph-probe.expected")
    );

    let author_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-author-probe.json"
    ))
    .unwrap();
    let mut standalone_author_output = BufferedOutput::default();
    NativeWriter
        .write(
            &author_document,
            &standalone_options,
            &mut context(),
            &mut standalone_author_output,
        )
        .unwrap();
    assert_eq!(
        standalone_author_output.main,
        include_bytes!("compat/native/writer/standalone-author-probe.expected")
    );

    let bool_metadata_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-bool-metadata-probe.json"
    ))
    .unwrap();
    let mut standalone_bool_metadata_output = BufferedOutput::default();
    NativeWriter
        .write(
            &bool_metadata_document,
            &standalone_options,
            &mut context(),
            &mut standalone_bool_metadata_output,
        )
        .unwrap();
    assert_eq!(
        standalone_bool_metadata_output.main,
        include_bytes!("compat/native/writer/standalone-bool-metadata-probe.expected")
    );

    let metadata_list_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-metadata-list-probe.json"
    ))
    .unwrap();
    let mut standalone_metadata_list_output = BufferedOutput::default();
    NativeWriter
        .write(
            &metadata_list_document,
            &standalone_options,
            &mut context(),
            &mut standalone_metadata_list_output,
        )
        .unwrap();
    assert_eq!(
        standalone_metadata_list_output.main,
        include_bytes!("compat/native/writer/standalone-metadata-list-probe.expected")
    );

    let metadata_pair_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-metadata-pair-probe.json"
    ))
    .unwrap();
    let mut standalone_metadata_pair_output = BufferedOutput::default();
    NativeWriter
        .write(
            &metadata_pair_document,
            &standalone_options,
            &mut context(),
            &mut standalone_metadata_pair_output,
        )
        .unwrap();
    assert_eq!(
        standalone_metadata_pair_output.main,
        include_bytes!("compat/native/writer/standalone-metadata-pair-probe.expected")
    );

    let title_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-title-probe.json"
    ))
    .unwrap();
    let mut standalone_title_output = BufferedOutput::default();
    NativeWriter
        .write(
            &title_document,
            &standalone_options,
            &mut context(),
            &mut standalone_title_output,
        )
        .unwrap();
    assert_eq!(
        standalone_title_output.main,
        include_bytes!("compat/native/writer/standalone-title-probe.expected")
    );

    let title_only_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-title-only-probe.json"
    ))
    .unwrap();
    let mut standalone_title_only_output = BufferedOutput::default();
    NativeWriter
        .write(
            &title_only_document,
            &standalone_options,
            &mut context(),
            &mut standalone_title_only_output,
        )
        .unwrap();
    assert_eq!(
        standalone_title_only_output.main,
        include_bytes!("compat/native/writer/standalone-title-only-probe.expected")
    );

    let inline_title_pair_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-inline-title-pair-probe.json"
    ))
    .unwrap();
    let mut inline_title_pair_output = BufferedOutput::default();
    NativeWriter
        .write(
            &inline_title_pair_document,
            &standalone_options,
            &mut context(),
            &mut inline_title_pair_output,
        )
        .unwrap();
    assert_eq!(
        inline_title_pair_output.main,
        include_bytes!("compat/native/writer/standalone-inline-title-pair-probe.expected")
    );

    let inline_title_pair_body_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-inline-title-pair-body-probe.json"
    ))
    .unwrap();
    let mut inline_title_pair_body_output = BufferedOutput::default();
    NativeWriter
        .write(
            &inline_title_pair_body_document,
            &standalone_options,
            &mut context(),
            &mut inline_title_pair_body_output,
        )
        .unwrap();
    assert_eq!(
        inline_title_pair_body_output.main,
        include_bytes!("compat/native/writer/standalone-inline-title-pair-body-probe.expected")
    );

    let escaped_title_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-escaped-title-probe.json"
    ))
    .unwrap();
    let mut standalone_escaped_title_output = BufferedOutput::default();
    NativeWriter
        .write(
            &escaped_title_document,
            &standalone_options,
            &mut context(),
            &mut standalone_escaped_title_output,
        )
        .unwrap();
    assert_eq!(
        standalone_escaped_title_output.main,
        include_bytes!("compat/native/writer/standalone-escaped-title-probe.expected")
    );

    let inline_title_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-inline-title-probe.json"
    ))
    .unwrap();
    let mut standalone_inline_title_output = BufferedOutput::default();
    NativeWriter
        .write(
            &inline_title_document,
            &standalone_options,
            &mut context(),
            &mut standalone_inline_title_output,
        )
        .unwrap();
    assert_eq!(
        standalone_inline_title_output.main,
        include_bytes!("compat/native/writer/standalone-inline-title-probe.expected")
    );

    let inline_title_only_document = folio_formats::json::decode(include_bytes!(
        "compat/native/writer/standalone-inline-title-only-probe.json"
    ))
    .unwrap();
    let mut standalone_inline_title_only_output = BufferedOutput::default();
    NativeWriter
        .write(
            &inline_title_only_document,
            &standalone_options,
            &mut context(),
            &mut standalone_inline_title_only_output,
        )
        .unwrap();
    assert_eq!(
        standalone_inline_title_only_output.main,
        include_bytes!("compat/native/writer/standalone-inline-title-only-probe.expected")
    );

    let unsupported_standalone = br#"{"pandoc-api-version":[1,23,1,2],"meta":{"keywords":{"t":"MetaString","c":"A"}},"blocks":[]}"#;
    let document = folio_formats::json::decode(unsupported_standalone).unwrap();
    let mut output = BufferedOutput::default();
    let options = FormatOptions {
        standalone: true,
        ..FormatOptions::default()
    };
    let error = NativeWriter
        .write(&document, &options, &mut context(), &mut output)
        .unwrap_err();
    assert!(error.to_string().contains("standalone native output"));

    let document =
        folio_formats::json::decode(include_bytes!("compat/native/writer/metadata-probe.json"))
            .unwrap();
    let mut output = BufferedOutput::default();
    NativeWriter
        .write(&document, &options, &mut context(), &mut output)
        .unwrap();
    assert_eq!(
        output.main,
        include_bytes!("compat/native/writer/metadata-standalone.expected")
    );

    let ordered_list = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"OrderedList","c":[[1,{"t":"LowerRoman"},{"t":"Period"}],[[{"t":"Para","c":[{"t":"Str","c":"one"}]}],[{"t":"Para","c":[{"t":"Str","c":"two"}]}]]]}]}"#;
    assert!(
        render(ordered_list)
            .unwrap_err()
            .contains("pinned numbering styles")
    );

    let definition_list = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"DefinitionList","c":[[[{"t":"Str","c":"term"}],[[{"t":"Plain","c":[{"t":"Str","c":"one"}]}],[{"t":"Plain","c":[{"t":"Str","c":"two"}]}]]]]}]}"#;
    let error = render(definition_list).unwrap_err();
    assert!(
        error.contains("definition lists support"),
        "unexpected rejection: {error}"
    );

    let registry = FormatRegistry::builtins();
    assert!(registry.writer("native").is_ok());
    assert!(registry.reader("native").is_ok());
}
