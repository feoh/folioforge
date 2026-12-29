use folio_formats::registry::{FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;

fn read(name: &str, source: &str) -> Result<Value, String> {
    read_with_options(name, source, FormatOptions::default())
}

fn read_with_options(name: &str, source: &str, options: FormatOptions) -> Result<Value, String> {
    read_with_source_name(name, source, options, None)
}

fn read_with_source_name(
    name: &str,
    source: &str,
    options: FormatOptions,
    source_name: Option<&str>,
) -> Result<Value, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader(name).map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: source_name.map(str::to_owned),
    })
    .map_err(|error| error.to_string())?;
    let document = reader
        .read(source.as_bytes(), &options, &mut context)
        .map_err(|error| error.to_string())?;
    serde_json::from_slice(&folio_formats::json::encode(&document).unwrap())
        .map_err(|error| error.to_string())
}

fn contains_constructor(document: &Value, constructor: &str) -> bool {
    match document {
        Value::Object(object) => {
            object.get("t").and_then(Value::as_str) == Some(constructor)
                || object
                    .values()
                    .any(|value| contains_constructor(value, constructor))
        }
        Value::Array(items) => items
            .iter()
            .any(|value| contains_constructor(value, constructor)),
        _ => false,
    }
}

#[test]
fn commonmark_reader_can_preserve_tabs_without_cli_preprocessing() {
    for profile in ["commonmark", "commonmark_x", "gfm"] {
        let source = "```\na\tb\n```\n";
        let ordinary = read(profile, source).unwrap();
        let preserved = read_with_options(
            profile,
            source,
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
        )
        .unwrap();
        assert_eq!(ordinary["blocks"][0]["c"][1], "a   b", "{profile}");
        assert_eq!(preserved["blocks"][0]["c"][1], "a\tb", "{profile}");
    }
}

#[test]
fn custom_tab_stops_control_indented_code_blocks_for_all_commonmark_profiles() {
    for profile in ["commonmark", "commonmark_x", "gfm"] {
        let tab_indented = "\tX\n";
        let narrow = read_with_options(
            profile,
            tab_indented,
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
        )
        .unwrap();
        let wide = read_with_options(
            profile,
            tab_indented,
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
        )
        .unwrap();
        assert_eq!(narrow["blocks"][0]["t"], "Para", "{profile}");
        assert_eq!(wide["blocks"][0]["t"], "CodeBlock", "{profile}");
        assert_eq!(wide["blocks"][0]["c"][1], "    X", "{profile}");

        let eight_spaces = "        X\n";
        let narrow = read_with_options(
            profile,
            eight_spaces,
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
        )
        .unwrap();
        let wide = read_with_options(
            profile,
            eight_spaces,
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
        )
        .unwrap();
        assert_eq!(narrow["blocks"][0]["c"][1], "    X", "{profile}");
        assert_eq!(wide["blocks"][0]["c"][1], "    X", "{profile}");
    }
}

#[test]
fn zero_tab_stop_is_rejected_by_the_direct_reader_api() {
    let error = read_with_options(
        "commonmark",
        "\tX\n",
        FormatOptions {
            tab_stop: Some(0),
            ..FormatOptions::default()
        },
    )
    .unwrap_err();
    assert!(error.contains("tab stop must be greater than zero"));
}

#[test]
fn commonmark_preserve_tabs_reaches_yaml_metadata_blocks() {
    let source = "---\nexample: |\n  ```\n  a\tb\n  ```\n---\n\nbody\n";
    let options = FormatOptions {
        preserve_tabs: true,
        ..FormatOptions::default()
    };
    let document = read_with_options("commonmark_x", source, options).unwrap();
    assert_eq!(document["meta"]["example"]["c"][0]["c"][1], "a\tb");
}

#[test]
fn commonmark_family_readers_parse_core_and_profile_specific_syntax() {
    let source = "<https://example.test/guide>\n\n*outer **nested** emphasis*\n\n| left | right |\n| --- | --- |\n| A | B |\n\n- [x] verify output\n\n<kbd>Ctrl+S</kbd>\n";
    for name in ["commonmark", "commonmark_x", "gfm"] {
        let document = read(name, source).unwrap();
        assert!(
            contains_constructor(&document, "Link"),
            "{name}: {document}"
        );
        assert!(
            contains_constructor(&document, "Emph"),
            "{name}: {document}"
        );
        assert!(
            contains_constructor(&document, "Strong"),
            "{name}: {document}"
        );
        assert!(
            contains_constructor(&document, "RawInline"),
            "{name}: {document}"
        );
        if name == "commonmark" {
            assert!(!contains_constructor(&document, "Table"));
            assert!(contains_constructor(&document, "BulletList"));
        } else {
            assert!(
                contains_constructor(&document, "Table"),
                "{name}: {document}"
            );
            assert!(
                contains_constructor(&document, "BulletList"),
                "{name}: {document}"
            );
        }
    }
}

#[test]
fn commonmark_family_matches_pandoc_314_reader_snapshots() {
    let source = include_str!("compat/common/reader/independent-commonmark.md");
    for (name, expected) in [
        (
            "commonmark",
            include_str!("compat/common/reader/independent-commonmark.expected.json"),
        ),
        (
            "commonmark_x",
            include_str!("compat/common/reader/independent-commonmark_x.expected.json"),
        ),
        (
            "gfm",
            include_str!("compat/common/reader/independent-gfm.expected.json"),
        ),
    ] {
        let actual = read(name, source).unwrap();
        let expected: Value = serde_json::from_str(expected).unwrap();
        assert_eq!(
            actual, expected,
            "{name} reader profile differs from Pandoc 3.14"
        );
    }
}

#[test]
fn commonmark_family_matches_pandoc_314_truncated_link_recovery() {
    let source = include_str!("compat/common/reader/truncated-link.md");
    for (name, expected) in [
        (
            "commonmark",
            include_str!("compat/common/reader/truncated-link-commonmark.expected.json"),
        ),
        (
            "commonmark_x",
            include_str!("compat/common/reader/truncated-link-commonmark_x.expected.json"),
        ),
        (
            "gfm",
            include_str!("compat/common/reader/truncated-link-gfm.expected.json"),
        ),
    ] {
        let actual = read(name, source).unwrap();
        let expected: Value = serde_json::from_str(expected).unwrap();
        assert_eq!(actual, expected, "{name} truncated-input recovery differs");
    }
}

#[test]
fn bare_uri_autolinking_is_enabled_only_for_gfm_by_default() {
    for name in ["commonmark", "commonmark_x", "gfm"] {
        let document = read(name, "Read https://example.test/guide now.\n").unwrap();
        assert_eq!(
            contains_constructor(&document, "Link"),
            name == "gfm",
            "{name}: {document}"
        );
    }
}

#[test]
fn strikeout_extension_override_matches_each_profile_default() {
    for (name, default_enabled) in [("commonmark", false), ("commonmark_x", true), ("gfm", true)] {
        let default = read(name, "~~marked~~\n").unwrap();
        assert_eq!(
            contains_constructor(&default, "Strikeout"),
            default_enabled,
            "{name} default: {default}"
        );
        let overridden = read_with_options(
            name,
            "~~marked~~\n",
            FormatOptions {
                extensions: vec![folio_formats::registry::ExtensionOverride {
                    name: "strikeout".into(),
                    enabled: !default_enabled,
                }],
                ..FormatOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            contains_constructor(&overridden, "Strikeout"),
            !default_enabled,
            "{name} override: {overridden}"
        );
    }
}

#[test]
fn commonmark_relative_path_rebasing_uses_the_supplied_source_name() {
    let (name, options) =
        format_with_overrides("commonmark_x+wikilinks_title_after_pipe+rebase_relative_paths");
    let source = include_str!("compat/common/reader/rebase-paths.md");
    let off: Value = serde_json::from_str(include_str!(
        "compat/common/reader/rebase-paths-off.expected.json"
    ))
    .unwrap();
    let on: Value = serde_json::from_str(include_str!(
        "compat/common/reader/rebase-paths-on.expected.json"
    ))
    .unwrap();
    assert_eq!(
        read_with_options(name, source, options.clone()).unwrap(),
        off
    );
    assert_eq!(
        read_with_source_name(
            name,
            source,
            options,
            Some("crates/folio-formats/tests/compat/common/reader/rebase-paths.md")
        )
        .unwrap(),
        on
    );
}

#[test]
fn commonmark_east_asian_line_break_extension_is_off_by_default_and_filters_soft_breaks() {
    let source = "東京\n入口\n=====\n\n*東京*\n入口\n\n東京\nA\n\n東京  \n入口\n";
    let default = read("commonmark_x", source).unwrap();
    assert_eq!(default["blocks"][0]["c"][2][1]["t"], "SoftBreak");
    let enabled = read_with_options(
        "commonmark_x",
        source,
        FormatOptions {
            extensions: vec![folio_formats::registry::ExtensionOverride {
                name: "east_asian_line_breaks".into(),
                enabled: true,
            }],
            ..FormatOptions::default()
        },
    )
    .unwrap();
    assert_eq!(enabled["blocks"][0]["c"][1][0], "東京-入口");
    assert_eq!(
        enabled["blocks"][0]["c"][2],
        serde_json::json!([
            {"t":"Str","c":"東京"}, {"t":"Str","c":"入口"}
        ])
    );
    assert_eq!(enabled["blocks"][1]["c"][1]["t"], "Str");
    assert_eq!(enabled["blocks"][2]["c"][1]["t"], "SoftBreak");
    assert_eq!(enabled["blocks"][3]["c"][1]["t"], "LineBreak");
}

#[test]
fn commonmark_family_readers_handle_empty_and_truncated_input_without_panicking() {
    for name in ["commonmark", "commonmark_x", "gfm"] {
        let empty = read(name, "").unwrap();
        assert_eq!(empty["blocks"], serde_json::json!([]));
        let _ = read(name, "[unfinished](<https://example.test/\n");
    }
}

const PROFILES: [&str; 3] = ["commonmark", "commonmark_x", "gfm"];

/// Split a Pandoc-style `name+ext-ext` format into its name and ordered overrides.
fn format_with_overrides(spec: &str) -> (&str, FormatOptions) {
    let name_end = spec.find(['+', '-']).unwrap_or(spec.len());
    let mut extensions = Vec::new();
    let mut rest = &spec[name_end..];
    while let Some(sign) = rest.chars().next() {
        let end = rest[1..]
            .find(['+', '-'])
            .map_or(rest.len(), |index| index + 1);
        extensions.push(folio_formats::registry::ExtensionOverride {
            name: rest[1..end].to_owned(),
            enabled: sign == '+',
        });
        rest = &rest[end..];
    }
    (
        &spec[..name_end],
        FormatOptions {
            extensions,
            ..FormatOptions::default()
        },
    )
}

fn assert_matches_snapshot(spec: &str, source: &str, expected: &str) {
    let (name, options) = format_with_overrides(spec);
    let actual = read_with_options(name, source, options).unwrap();
    let expected: Value = serde_json::from_str(expected).unwrap();
    assert_eq!(actual, expected, "{spec} differs from Pandoc 3.14");
}

#[test]
fn commonmark_family_matches_pandoc_314_on_real_world_readme() {
    let source = include_str!("compat/common/reader/harborlight-readme.md");
    for (name, expected) in [
        (
            "commonmark",
            include_str!("compat/common/reader/harborlight-readme-commonmark.expected.json"),
        ),
        (
            "commonmark_x",
            include_str!("compat/common/reader/harborlight-readme-commonmark_x.expected.json"),
        ),
        (
            "gfm",
            include_str!("compat/common/reader/harborlight-readme-gfm.expected.json"),
        ),
    ] {
        assert_matches_snapshot(name, source, expected);
    }
}

#[test]
fn commonmark_family_extension_defaults_and_overrides_match_pandoc_314() {
    let source = include_str!("compat/common/reader/extension-probe.md");
    for (spec, expected) in [
        (
            "commonmark",
            include_str!("compat/common/reader/extension-probe-commonmark.expected.json"),
        ),
        (
            "commonmark_x",
            include_str!("compat/common/reader/extension-probe-commonmark_x.expected.json"),
        ),
        (
            "gfm",
            include_str!("compat/common/reader/extension-probe-gfm.expected.json"),
        ),
        (
            "commonmark+pipe_tables+task_lists+strikeout+autolink_bare_uris+footnotes+tex_math_dollars+tex_math_gfm+smart+subscript+superscript+alerts+gfm_auto_identifiers+yaml_metadata_block-raw_html+attributes+bracketed_spans+definition_lists+emoji+fancy_lists+fenced_divs+implicit_header_references+raw_attribute",
            include_str!("compat/common/reader/extension-probe-commonmark-flipped.expected.json"),
        ),
        (
            "commonmark_x-pipe_tables-task_lists-strikeout+autolink_bare_uris-footnotes-tex_math_dollars+tex_math_gfm-smart-subscript-superscript-alerts-gfm_auto_identifiers-yaml_metadata_block-raw_html-attributes-bracketed_spans-definition_lists-emoji-fancy_lists-fenced_divs-implicit_header_references-raw_attribute",
            include_str!("compat/common/reader/extension-probe-commonmark_x-flipped.expected.json"),
        ),
        (
            "gfm-pipe_tables-task_lists-strikeout-autolink_bare_uris-footnotes-tex_math_dollars-tex_math_gfm+smart+subscript+superscript-alerts-gfm_auto_identifiers-yaml_metadata_block-raw_html+attributes+bracketed_spans+definition_lists-emoji+fancy_lists+fenced_divs+implicit_header_references+raw_attribute",
            include_str!("compat/common/reader/extension-probe-gfm-flipped.expected.json"),
        ),
    ] {
        assert_matches_snapshot(spec, source, expected);
    }
}

#[test]
fn commonmark_family_empty_input_matches_pandoc_314() {
    for name in PROFILES {
        assert_matches_snapshot(
            name,
            include_str!("compat/common/reader/empty.md"),
            include_str!("compat/common/reader/empty.expected.json"),
        );
    }
}

#[test]
fn malformed_front_matter_is_text_for_commonmark_and_an_error_elsewhere() {
    let source = include_str!("compat/common/reader/malformed-yaml.md");
    assert_matches_snapshot(
        "commonmark",
        source,
        include_str!("compat/common/reader/malformed-yaml-commonmark.expected.json"),
    );
    for name in ["commonmark_x", "gfm"] {
        let error = read(name, source).unwrap_err();
        assert!(error.contains("parsing YAML metadata"), "{name}: {error}");
    }
}

#[test]
fn embedded_data_images_are_stored_once_in_the_media_store() {
    let registry = FormatRegistry::builtins();
    let source = include_str!("compat/common/reader/extension-probe.md");
    for name in PROFILES {
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: folio_core::resource::ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let document = registry
            .reader(name)
            .unwrap()
            .read(source.as_bytes(), &FormatOptions::default(), &mut context)
            .unwrap();
        assert_eq!(document.media_references.len(), 1, "{name}");
        assert_eq!(document.media.total_bytes(), 5, "{name}");
    }
}

#[test]
fn excessive_nesting_is_a_bounded_error_not_a_crash() {
    let quotes = format!("{} deep\n", ">".repeat(5_000));
    let lists = format!("{}deep\n", "- ".repeat(5_000));
    let emphasis = format!("{}x{}\n", "*a ".repeat(5_000), " b*".repeat(5_000));
    let images = format!("{}x{}\n", "![a".repeat(5_000), "](u)".repeat(5_000));
    for name in PROFILES {
        for source in [&quotes, &lists, &emphasis, &images] {
            let error = read(name, source).unwrap_err();
            assert!(error.contains("nesting limit"), "{name}: {error}");
        }
    }
}

#[test]
fn unterminated_raw_html_and_unmatched_closers_stay_fast() {
    let comments = "x <!-- ".repeat(50_000);
    let closers = "a* ".repeat(50_000);
    for name in PROFILES {
        let started = std::time::Instant::now();
        read(name, &comments).unwrap();
        read(name, &closers).unwrap();
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "{name} took {:?}",
            started.elapsed()
        );
    }
}

#[test]
fn unknown_extensions_are_rejected() {
    let (name, options) = format_with_overrides("gfm+no_such_extension");
    assert!(
        read_with_options(name, "x\n", options)
            .unwrap_err()
            .contains("unknown extension")
    );
}

#[test]
fn sourcepos_matches_pandoc_314_and_changes_nothing_when_disabled() {
    let source = include_str!("compat/common/reader/sourcepos-probe.md");
    let (name, options) = format_with_overrides("commonmark_x+sourcepos");
    let ranged = read_with_source_name(name, source, options, Some("sourcepos-probe.md")).unwrap();
    let expected = include_str!("compat/common/reader/sourcepos-probe.expected.json");
    assert_eq!(ranged, serde_json::from_str::<Value>(expected).unwrap());

    let (name, options) = format_with_overrides("commonmark_x-sourcepos");
    let plain = read_with_options(name, source, options).unwrap();
    assert_eq!(plain, read(name, source).unwrap());
    assert!(!plain.to_string().contains("data-pos"));
}
