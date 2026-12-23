use folio_formats::json;
use folio_formats::markdown::MarkdownOptions;
use folio_formats::md::MarkdownReader;
use folio_formats::registry::{
    Direction, ExtensionOverride, FormatOptions, FormatRegistry, Reader,
};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

const FORMATS: &[&str] = &[
    "markdown",
    "markdown_strict",
    "markdown_mmd",
    "markdown_phpextra",
    "markdown_github",
];

fn new_context() -> ConversionContext {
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
fn pinned_reader_profiles_match_full_reference_trees() {
    let fixture_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/compat/md/reader");
    let source = std::fs::read(fixture_dir.join("release-checklist.md")).unwrap();
    for format in FORMATS {
        let expected_bytes =
            std::fs::read(fixture_dir.join(format!("release-checklist-{format}.json"))).unwrap();
        let expected: serde_json::Value = serde_json::from_slice(&expected_bytes).unwrap();
        let reader = MarkdownReader::new(format);
        let document = reader
            .read(&source, &FormatOptions::default(), &mut new_context())
            .unwrap();
        let actual: serde_json::Value =
            serde_json::from_slice(&json::encode(&document).unwrap()).unwrap();
        assert_eq!(
            actual, expected,
            "reader profile {format} diverged from its full Pandoc 3.14 tree"
        );
        assert_eq!(
            document.media_references.len(),
            1,
            "{format} image reference"
        );
        assert_eq!(
            document.media.total_bytes(),
            5,
            "{format} embedded image bytes"
        );
    }
}

#[test]
fn custom_tab_stops_are_available_through_the_direct_markdown_reader_api() {
    for format in FORMATS {
        let reader = MarkdownReader::new(format);
        let narrow = reader
            .read(
                b"        X\n",
                &FormatOptions {
                    tab_stop: Some(2),
                    ..FormatOptions::default()
                },
                &mut new_context(),
            )
            .unwrap();
        let wide = reader
            .read(
                b"        X\n",
                &FormatOptions {
                    tab_stop: Some(8),
                    ..FormatOptions::default()
                },
                &mut new_context(),
            )
            .unwrap();
        let narrow: serde_json::Value =
            serde_json::from_slice(&json::encode(&narrow).unwrap()).unwrap();
        let wide: serde_json::Value =
            serde_json::from_slice(&json::encode(&wide).unwrap()).unwrap();
        assert_eq!(narrow["blocks"][0]["c"][1], "      X", "{format}");
        assert_eq!(wide["blocks"][0]["c"][1], "X", "{format}");
        for tab_stop in [2, 8] {
            let tab_indented = reader
                .read(
                    b"\tX\n",
                    &FormatOptions {
                        tab_stop: Some(tab_stop),
                        ..FormatOptions::default()
                    },
                    &mut new_context(),
                )
                .unwrap();
            let tab_indented: serde_json::Value =
                serde_json::from_slice(&json::encode(&tab_indented).unwrap()).unwrap();
            assert_eq!(tab_indented["blocks"][0]["t"], "CodeBlock", "{format}");
            assert_eq!(tab_indented["blocks"][0]["c"][1], "X", "{format}");
        }
    }
}

#[test]
fn direct_markdown_reader_bounds_tab_expansion() {
    let error = MarkdownReader::new("markdown")
        .read(
            b"\tX\n",
            &FormatOptions {
                tab_stop: Some(usize::MAX),
                ..FormatOptions::default()
            },
            &mut new_context(),
        )
        .unwrap_err();
    assert!(error.to_string().contains("128 MiB source limit"));
    let preserved_error = MarkdownReader::new("markdown")
        .read(
            b"\tX\n",
            &FormatOptions {
                tab_stop: Some(usize::MAX),
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            &mut new_context(),
        )
        .unwrap_err();
    assert!(preserved_error.to_string().contains("128 MiB source limit"));
}

#[test]
fn preserve_tabs_is_available_through_the_direct_markdown_reader_api() {
    let reader = MarkdownReader::new("markdown");
    let document = reader
        .read(
            b"```\na\tb\n```\n",
            &FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            &mut new_context(),
        )
        .unwrap();
    let document: serde_json::Value =
        serde_json::from_slice(&json::encode(&document).unwrap()).unwrap();
    assert_eq!(document["blocks"][0]["c"][1], "a\tb");
}

#[test]
fn markdown_tab_indentation_and_preservation_match_pinned_reference() {
    let fixture_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/compat/md/reader");
    let source = std::fs::read(fixture_dir.join("tab-indentation.md")).unwrap();
    let variants = [
        (FormatOptions::default(), "default"),
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            "stop-2",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            "stop-8",
        ),
        (
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            "preserve",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                preserve_tabs: false,
                ..FormatOptions::default()
            },
            "preserve-false-stop-8",
        ),
    ];
    for format in FORMATS {
        let reader = MarkdownReader::new(format);
        for (options, case) in &variants {
            let document = reader.read(&source, options, &mut new_context()).unwrap();
            let actual: serde_json::Value =
                serde_json::from_slice(&json::encode(&document).unwrap()).unwrap();
            let expected: serde_json::Value = serde_json::from_slice(
                &std::fs::read(fixture_dir.join(format!("tab-indentation.{case}.expected.json")))
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(actual, expected, "{format} {case}");
        }
    }
    let boundary_source = "\u{feff}- item\r\n\tcontinued\r\n\r\n    É\twide\r\n".as_bytes();
    for options in [
        FormatOptions {
            preserve_tabs: true,
            ..FormatOptions::default()
        },
        FormatOptions {
            tab_stop: Some(8),
            preserve_tabs: false,
            ..FormatOptions::default()
        },
    ] {
        let document = MarkdownReader::new("markdown")
            .read(boundary_source, &options, &mut new_context())
            .unwrap();
        let actual: serde_json::Value =
            serde_json::from_slice(&json::encode(&document).unwrap()).unwrap();
        assert_eq!(
            actual["blocks"],
            serde_json::json!([{"t":"BulletList","c":[[{"t":"Para","c":[{"t":"Str","c":"item"},{"t":"SoftBreak"},{"t":"Str","c":"continued"}]},{"t":"Para","c":[{"t":"Str","c":"É"},{"t":"Space"},{"t":"Str","c":"wide"}]}]]}]),
        );
    }
}

#[test]
fn format_profiles_keep_defaults_distinct_and_allow_ordered_overrides() {
    let markdown = MarkdownOptions::for_format("markdown").unwrap();
    let strict = MarkdownOptions::for_format("markdown_strict").unwrap();
    let mmd = MarkdownOptions::for_format("markdown_mmd").unwrap();
    let github = MarkdownOptions::for_format("markdown_github").unwrap();
    assert!(markdown.extension_enabled("yaml_metadata_block"));
    assert!(!strict.extension_enabled("yaml_metadata_block"));
    assert!(mmd.extension_enabled("mmd_title_block"));
    assert!(github.extension_enabled("autolink_bare_uris"));
    assert!(!github.extension_enabled("citations"));

    let overridden = MarkdownOptions::for_format("markdown_github")
        .unwrap()
        .apply_overrides(&[
            ExtensionOverride {
                name: "citations".into(),
                enabled: true,
            },
            ExtensionOverride {
                name: "citations".into(),
                enabled: false,
            },
        ])
        .unwrap();
    assert!(!overridden.extension_enabled("citations"));

    let registry = FormatRegistry::builtins();
    assert!(
        registry
            .canonical_name(Direction::Input, "markdown_github")
            .is_some()
    );
    assert!(
        registry
            .canonical_name(Direction::Input, "commonmark")
            .is_some()
    );
    assert!(
        registry
            .canonical_name(Direction::Input, "commonmark_x")
            .is_some()
    );
    assert!(registry.canonical_name(Direction::Input, "gfm").is_some());
    assert!(
        registry
            .validate_options(
                Direction::Input,
                "markdown_github",
                &FormatOptions {
                    extensions: vec![ExtensionOverride {
                        name: "no_such_extension".into(),
                        enabled: false,
                    }],
                    ..Default::default()
                },
            )
            .is_err()
    );

    let source = b"---\ntitle: Override probe\n---\nbody\n";
    let enabled = MarkdownReader::new("markdown_strict")
        .read(
            source,
            &FormatOptions {
                extensions: vec![ExtensionOverride {
                    name: "yaml_metadata_block".into(),
                    enabled: true,
                }],
                ..Default::default()
            },
            &mut new_context(),
        )
        .unwrap();
    assert!(enabled.metadata.contains_key("title"));
    let disabled = MarkdownReader::new("markdown")
        .read(
            source,
            &FormatOptions {
                extensions: vec![ExtensionOverride {
                    name: "yaml_metadata_block".into(),
                    enabled: false,
                }],
                ..Default::default()
            },
            &mut new_context(),
        )
        .unwrap();
    assert!(disabled.metadata.is_empty());
}

#[test]
fn markdown_reader_handles_empty_and_malformed_sources_without_panicking() {
    let reader = MarkdownReader::new("markdown");
    let mut context = new_context();
    let empty = reader
        .read(b"", &FormatOptions::default(), &mut context)
        .unwrap();
    assert!(empty.blocks.is_empty());
    assert!(empty.metadata.is_empty());

    let mut context = new_context();
    assert!(
        reader
            .read(
                b"---\ntitle: [x\n---\n",
                &FormatOptions::default(),
                &mut context
            )
            .is_err()
    );

    let mut context = new_context();
    assert!(
        reader
            .read(&[0xff], &FormatOptions::default(), &mut context)
            .is_err()
    );
}
