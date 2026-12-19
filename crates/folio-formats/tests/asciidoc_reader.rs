use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use std::path::{Path, PathBuf};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/asciidoc/reader");

fn context(root: PathBuf, source: Option<String>) -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: root.clone(),
        allowed_roots: vec![root],
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source,
    })
    .unwrap()
}

fn read_with_context(
    source: &[u8],
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<folio_core::model::Document, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry
        .reader("asciidoc")
        .map_err(|error| error.to_string())?;
    reader
        .read(source, options, context)
        .map_err(|error| error.to_string())
}

fn read(source: &[u8], options: &FormatOptions) -> Result<folio_core::model::Document, String> {
    let mut context = context(std::env::temp_dir(), None);
    read_with_context(source, options, &mut context)
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

fn encoded(document: &folio_core::model::Document) -> Value {
    serde_json::from_slice(&folio_formats::json::encode(document).unwrap()).unwrap()
}

fn expected(name: &str) -> Value {
    serde_json::from_slice(&fixture(&format!("{name}.expected.json"))).unwrap()
}

#[test]
fn pinned_ordinary_block_and_empty_fixtures_match() {
    for name in [
        "ordinary",
        "blocks",
        "minimal",
        "empty",
        "block-title",
        "titled-source",
        "titled-list",
        "titled-table",
        "titled-description",
    ] {
        let document = read(&fixture(&format!("{name}.adoc")), &FormatOptions::default())
            .unwrap_or_else(|error| panic!("{name}.adoc: {error}"));
        assert_eq!(encoded(&document), expected(name), "{name}.adoc differs");
    }
}

#[test]
fn table_titles_become_captions_without_changing_untitled_tables() {
    let titled = read(&fixture("titled-table.adoc"), &FormatOptions::default()).unwrap();
    let titled_json = encoded(&titled);
    assert_eq!(titled_json["blocks"][0]["t"], "Table");
    assert_eq!(
        titled_json["blocks"][0]["c"][1],
        serde_json::json!([null, [{"t":"Plain","c":[{"t":"Str","c":"Quarterly"},{"t":"Space"},{"t":"Str","c":"results"}]}]])
    );

    let untitled = read(&fixture("ordinary.adoc"), &FormatOptions::default()).unwrap();
    let untitled_json = encoded(&untitled);
    let table = untitled_json["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|block| block["t"] == "Table")
        .unwrap();
    assert_eq!(table["c"][1], serde_json::json!([null, []]));
}

#[test]
fn direct_reader_leading_tabs_select_literal_block_or_plain_text() {
    let source = b"\tX\n\tY\n";
    let default = read(source, &FormatOptions::default()).unwrap();
    assert_eq!(
        encoded(&default)["blocks"],
        serde_json::json!([{"t":"CodeBlock","c":[["",[],[]],"X\nY\n"]}])
    );

    let preserved = read(
        source,
        &FormatOptions {
            preserve_tabs: true,
            ..FormatOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        encoded(&preserved)["blocks"],
        serde_json::json!([{"t":"Para","c":[{"t":"Str","c":"X"},{"t":"SoftBreak"},{"t":"Str","c":"Y"}]}])
    );

    let continuation = read(b"A\n\tX\nB\n", &FormatOptions::default()).unwrap();
    assert_eq!(
        encoded(&continuation)["blocks"],
        serde_json::json!([{"t":"Para","c":[{"t":"Str","c":"A"},{"t":"SoftBreak"},{"t":"Str","c":"X"},{"t":"SoftBreak"},{"t":"Str","c":"B"}]}])
    );

    let after_blank = read(b"A\n\n\tX\n", &FormatOptions::default()).unwrap();
    assert_eq!(
        encoded(&after_blank)["blocks"],
        serde_json::json!([
            {"t":"Para","c":[{"t":"Str","c":"A"}]},
            {"t":"CodeBlock","c":[["",[],[]],"X\n"]}
        ])
    );
}

#[test]
fn leading_tab_preprocessing_respects_the_source_size_limit() {
    let source = "\tX\n\n".repeat(30_000);
    assert!(
        read(source.as_bytes(), &FormatOptions::default())
            .unwrap_err()
            .contains("1 MiB reader limit")
    );
}

#[test]
fn direct_reader_tab_options_expand_by_width_or_preserve_literal_tabs() {
    let source = b"----\na\tb\n----\n";
    let default = read(source, &FormatOptions::default()).unwrap();
    let wide = read(
        source,
        &FormatOptions {
            tab_stop: Some(8),
            ..FormatOptions::default()
        },
    )
    .unwrap();
    let preserved = read(
        source,
        &FormatOptions {
            preserve_tabs: true,
            ..FormatOptions::default()
        },
    )
    .unwrap();
    assert_eq!(encoded(&default)["blocks"][0]["c"][1], "a   b");
    assert_eq!(encoded(&wide)["blocks"][0]["c"][1], "a       b");
    assert_eq!(encoded(&preserved)["blocks"][0]["c"][1], "a\tb");
    assert!(
        read(
            source,
            &FormatOptions {
                tab_stop: Some(0),
                ..FormatOptions::default()
            }
        )
        .unwrap_err()
        .contains("tab stop must be greater than zero")
    );
    assert!(
        read(
            b"A\tB",
            &FormatOptions {
                tab_stop: Some(usize::MAX),
                ..FormatOptions::default()
            }
        )
        .unwrap_err()
        .contains("1 MiB reader limit")
    );
}

#[test]
fn includes_are_resolved_with_granted_source_access() {
    let source_path = Path::new(FIXTURES).join("include.adoc");
    let mut context = context(
        Path::new(FIXTURES).to_owned(),
        Some(source_path.display().to_string()),
    );
    let document = read_with_context(
        &fixture("include.adoc"),
        &FormatOptions::default(),
        &mut context,
    )
    .expect("granted include should parse");
    let json = encoded(&document);
    let included = &json["blocks"][1];
    assert_eq!(included["t"], "Div");
    assert_eq!(included["c"][0][1], serde_json::json!(["included"]));
    let included_path = source_path
        .parent()
        .unwrap()
        .join("fragments/paragraph.adoc");
    // The reader records the include's resolved path, which is canonical; on
    // Windows canonical paths carry the \\?\ verbatim prefix.
    let included_path = included_path.canonicalize().unwrap_or(included_path);
    assert_eq!(
        included["c"][0][2][0][1],
        serde_json::json!(included_path.display().to_string())
    );
}

#[test]
fn included_source_blocks_preserve_tabs_and_include_provenance() {
    let source_path = Path::new(FIXTURES).join("include-source/index.adoc");
    let source_root = source_path.parent().unwrap().to_owned();
    let mut context = context(source_root, Some(source_path.display().to_string()));
    let document = read_with_context(
        &fixture("include-source/index.adoc"),
        &FormatOptions {
            tab_stop: Some(2),
            ..FormatOptions::default()
        },
        &mut context,
    )
    .expect("included source block should parse");
    let json = encoded(&document);
    assert_eq!(json["blocks"][0]["t"], "Div");
    assert_eq!(
        json["blocks"][0]["c"][0][1],
        serde_json::json!(["included"])
    );
    assert_eq!(
        json["blocks"][0]["c"][1],
        serde_json::json!([{"t":"CodeBlock","c":[["",[],[]],"\talpha\tbeta"]}])
    );
}

#[test]
fn local_images_are_embedded_by_digest_without_losing_the_logical_path() {
    let mut context = context(Path::new(FIXTURES).to_owned(), None);
    let document = read_with_context(
        &fixture("image.adoc"),
        &FormatOptions::default(),
        &mut context,
    )
    .expect("granted local image should resolve");
    assert_eq!(document.media_references.len(), 1);
    let reference = &document.media_references[0];
    assert_eq!(reference.logical_path, "diagram.svg");
    let asset = document
        .media
        .get(&reference.digest)
        .expect("media digest should be stored");
    assert_eq!(asset.bytes.as_ref(), fixture("diagram.svg"));
}

#[test]
fn include_outside_granted_root_is_rejected_without_reading_it() {
    let unique = format!("folioforge-asciidoc-include-{}", std::process::id());
    let root = std::env::temp_dir().join(&unique);
    let outside = std::env::temp_dir().join(format!("{unique}-outside.adoc"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(&outside, "outside sentinel").unwrap();
    let input = root.join("input.adoc");
    let mut context = context(root.clone(), Some(input.display().to_string()));
    let include = format!("include::../{unique}-outside.adoc[]");
    let result = read_with_context(include.as_bytes(), &FormatOptions::default(), &mut context);
    let sentinel = std::fs::read_to_string(&outside).unwrap();
    let _ = std::fs::remove_file(&outside);
    let _ = std::fs::remove_dir_all(&root);
    let error = result.unwrap_err();
    assert!(error.contains("root"), "unexpected include error: {error}");
    assert_eq!(sentinel, "outside sentinel");
}

#[test]
fn malformed_includes_unknown_extensions_and_limits_fail_explicitly() {
    assert!(read(&fixture("malformed.adoc"), &FormatOptions::default()).is_err());
    let titled_source = read(
        b".A titled source block\n[source,rust]\n----\nfn main() {}\n----",
        &FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(encoded(&titled_source), expected("titled-source"));
    let options = FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "not_a_real_extension".to_owned(),
            enabled: true,
        }],
        ..FormatOptions::default()
    };
    assert!(
        read(b"Paragraph.", &options)
            .unwrap_err()
            .contains("unknown extension")
    );
    assert!(
        read(&vec![b'a'; 1_048_577], &FormatOptions::default())
            .unwrap_err()
            .contains("1 MiB")
    );
}

#[test]
fn identifier_and_east_asian_extensions_match_pinned_on_off_snapshots() {
    let identifiers = fixture("identifiers.adoc");
    let default = encoded(&read(&identifiers, &FormatOptions::default()).unwrap());
    assert_eq!(default, expected("identifiers"));
    for (extension, enabled, snapshot) in [
        ("auto_identifiers", false, "identifiers.auto-off"),
        ("gfm_auto_identifiers", true, "identifiers.gfm-on"),
        ("gfm_auto_identifiers", false, "identifiers.gfm-off"),
        ("ascii_identifiers", true, "identifiers.ascii-on"),
        ("ascii_identifiers", false, "identifiers.ascii-off"),
    ] {
        let options = FormatOptions {
            extensions: vec![ExtensionOverride {
                name: extension.to_owned(),
                enabled,
            }],
            ..FormatOptions::default()
        };
        assert_eq!(
            encoded(&read(&identifiers, &options).unwrap()),
            expected(snapshot),
            "{extension} enabled={enabled} differs"
        );
    }

    let east_asian = fixture("east-asian.adoc");
    for (enabled, snapshot) in [(false, "east-asian"), (true, "east-asian.enabled")] {
        let options = FormatOptions {
            extensions: vec![ExtensionOverride {
                name: "east_asian_line_breaks".to_owned(),
                enabled,
            }],
            ..FormatOptions::default()
        };
        assert_eq!(
            encoded(&read(&east_asian, &options).unwrap()),
            expected(snapshot),
            "east_asian_line_breaks enabled={enabled} differs"
        );
    }
}
