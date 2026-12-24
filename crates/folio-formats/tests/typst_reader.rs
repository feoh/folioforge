use folio_formats::extensions::accepts;
use folio_formats::registry::Direction;
use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use std::path::Path;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/typst/reader");

fn read_document(
    source: &[u8],
    options: &FormatOptions,
) -> Result<folio_core::model::Document, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry
        .reader("typst")
        .map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .map_err(|error| error.to_string())?;
    reader
        .read(source, options, &mut context)
        .map_err(|error| error.to_string())
}

fn read_json(source: &[u8]) -> Result<Value, String> {
    let document = read_document(source, &FormatOptions::default())?;
    serde_json::from_slice(&folio_formats::json::encode(&document).unwrap())
        .map_err(|error| error.to_string())
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

fn expected(name: &str) -> Value {
    serde_json::from_slice(&fixture(&format!("{name}.expected.json"))).unwrap()
}

fn extensions(values: &[(&str, bool)]) -> FormatOptions {
    FormatOptions {
        extensions: values
            .iter()
            .map(|(name, enabled)| ExtensionOverride {
                name: (*name).to_owned(),
                enabled: *enabled,
            })
            .collect(),
        ..FormatOptions::default()
    }
}

fn extension(name: &str, enabled: bool) -> FormatOptions {
    extensions(&[(name, enabled)])
}

#[test]
fn ordinary_empty_and_minimal_fixtures_match_pinned_reference_json() {
    for name in [
        "release-summary",
        "extensions",
        "lists",
        "identifiers",
        "minimal",
        "empty",
    ] {
        assert_eq!(
            read_json(&fixture(&format!("{name}.typ"))).unwrap(),
            expected(name),
            "{name}.typ differs"
        );
    }
}

#[test]
fn tab_options_match_pandoc_314_and_bound_normalization() {
    let source = fixture("tab-options.typ");
    for (options, snapshot) in [
        (FormatOptions::default(), "tab-options.default"),
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            "tab-options.stop-2",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            "tab-options.stop-8",
        ),
        (
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            "tab-options.preserve",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                preserve_tabs: false,
                ..FormatOptions::default()
            },
            "tab-options.preserve-false-stop-8",
        ),
    ] {
        let document = read_document(&source, &options).unwrap();
        let actual: Value =
            serde_json::from_slice(&folio_formats::json::encode(&document).unwrap()).unwrap();
        assert_eq!(actual, expected(snapshot), "{snapshot}");
    }

    for tab_stop in [Some(0), Some(usize::MAX)] {
        let options = FormatOptions {
            tab_stop,
            ..FormatOptions::default()
        };
        assert!(read_document(b"```\na\tb\n```\n", &options).is_err());
    }
}

#[test]
fn tab_normalization_handles_bom_crlf_and_preserved_tabs() {
    let source = String::from_utf8(fixture("tab-options.typ")).unwrap();
    let source = format!("\u{feff}{}", source.replace('\n', "\r\n"));
    let document = read_document(source.as_bytes(), &FormatOptions::default()).unwrap();
    let actual: Value =
        serde_json::from_slice(&folio_formats::json::encode(&document).unwrap()).unwrap();
    assert_eq!(actual, expected("tab-options.default"));
}

#[test]
fn identifier_extensions_match_the_pinned_reader() {
    let source = fixture("identifiers.typ");
    assert_eq!(read_json(&source).unwrap(), expected("identifiers"));
    for (options, snapshot) in [
        (
            extensions(&[("auto_identifiers", true)]),
            "identifiers-auto",
        ),
        (
            extensions(&[("auto_identifiers", true), ("gfm_auto_identifiers", true)]),
            "identifiers.typ-gfm",
        ),
        (
            extensions(&[("auto_identifiers", true), ("ascii_identifiers", true)]),
            "identifiers-ascii",
        ),
    ] {
        let document = read_document(&source, &options).unwrap();
        let actual =
            serde_json::from_slice::<Value>(&folio_formats::json::encode(&document).unwrap())
                .unwrap();
        assert_eq!(actual, expected(snapshot), "{snapshot}");
    }
}

#[test]
fn citations_and_typst_quote_normalization_are_unaffected_by_pandoc_extension_flags() {
    let source = fixture("extensions.typ");
    let baseline = read_json(&source).unwrap();
    for name in ["citations", "smart", "east_asian_line_breaks"] {
        for enabled in [false, true] {
            let document = read_document(&source, &extension(name, enabled)).unwrap();
            let actual =
                serde_json::from_slice::<Value>(&folio_formats::json::encode(&document).unwrap())
                    .unwrap();
            assert_eq!(actual, baseline, "{name}={enabled}");
        }
    }
}

#[test]
fn standalone_mode_does_not_change_typst_reader_output() {
    let options = FormatOptions {
        standalone: true,
        ..FormatOptions::default()
    };
    let document = read_document(&fixture("release-summary.typ"), &options).unwrap();
    let actual =
        serde_json::from_slice::<Value>(&folio_formats::json::encode(&document).unwrap()).unwrap();
    assert_eq!(actual, expected("release-summary"));
}

#[test]
fn malformed_and_truncated_typst_is_rejected_without_panicking() {
    let error = read_json(&fixture("malformed.typ")).unwrap_err();
    assert!(error.contains("malformed Typst input"), "{error}");
}

#[test]
fn file_access_constructs_are_rejected_without_reading_a_disallowed_file() {
    let base = std::env::temp_dir().join(format!("folioforge-typst-reader-{}", std::process::id()));
    let input = base.join("input");
    std::fs::create_dir_all(&input).unwrap();
    let sentinel = base.join("private.typ");
    std::fs::write(&sentinel, "This file must not be read or evaluated.\n").unwrap();
    let before = std::fs::read(&sentinel).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: input.clone(),
        allowed_roots: vec![input],
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("typst").unwrap();
    for source in [
        b"#include \"../private.typ\"\n".as_slice(),
        b"#import \"../private.typ\": private_value\n",
    ] {
        let error = reader
            .read(source, &FormatOptions::default(), &mut context)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("unsupported or unsafe Typst syntax"),
            "{error}"
        );
    }
    assert_eq!(std::fs::read(&sentinel).unwrap(), before);
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn only_a_refused_file_is_reported_as_a_file_access_failure() {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: FIXTURES.into(),
        allowed_roots: vec![FIXTURES.into()],
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("typst").unwrap();
    for (source, file) in [
        ("#include \"tides.typ\"", true),
        ("#import \"tides.typ\": low", true),
        ("#read(\"tides.txt\")", true),
        ("#read(\"@tides.txt\")", true),
        ("#yaml(\"tides.yaml\")", true),
        ("#json(\"@tide-table.json\")", true),
        ("#import \"@preview/tides:1.0.0\": low", false),
        ("#include \"@preview/tides:1.0.0\"", false),
        ("#assert(false, message: \"file access denied\")", false),
        ("#read()", false),
    ] {
        let error = reader
            .read(source.as_bytes(), &FormatOptions::default(), &mut context)
            .unwrap_err();
        assert_eq!(error.file_access_denied, file, "{source}: {error}");
    }
}

#[test]
fn image_resources_are_embedded_with_a_verified_digest() {
    let fixture_root = Path::new(FIXTURES);
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("typst").unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: fixture_root.to_owned(),
        allowed_roots: vec![fixture_root.to_owned()],
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: Some(
            fixture_root
                .join("image.typ")
                .to_string_lossy()
                .into_owned(),
        ),
    })
    .unwrap();
    let document = reader
        .read(
            &fixture("image.typ"),
            &FormatOptions::default(),
            &mut context,
        )
        .unwrap();
    assert_eq!(document.media.len(), 1);
    assert_eq!(document.media_references.len(), 1);
    let reference = &document.media_references[0];
    let asset = document.media.get(&reference.digest).unwrap();
    assert_eq!(asset.bytes.as_ref(), fixture("diagram.svg"));
    let hash = asset
        .digest
        .0
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    assert_eq!(
        hash,
        "bf0892103ddf583f090d80b992e6a0c3be0f39d6c36994a77f1d16fa5c54ef33"
    );
    assert_eq!(asset.logical_paths[0], "diagram.svg");
    // As in the reference converter, the path includes the input's directory.
    let path = format!("{}/diagram.svg", fixture_root.to_string_lossy());
    assert_eq!(reference.logical_path, path);
}

#[test]
fn remote_images_remain_references_without_network_access() {
    let document = read_document(
        b"#image(\"https://example.test/diagram.svg\")",
        &FormatOptions::default(),
    )
    .unwrap();
    assert!(document.media.is_empty());
    assert!(document.media_references.is_empty());
    let folio_core::model::Block::Para(inlines) = &document.blocks[0] else {
        panic!("image should be in a paragraph");
    };
    let folio_core::model::Inline::Image(_, _, target) = &inlines[0] else {
        panic!("expected image inline");
    };
    assert_eq!(target.url, "https://example.test/diagram.svg");
}

#[test]
fn image_paths_outside_the_granted_root_stay_references_without_reading() {
    let base = std::env::temp_dir().join(format!("folioforge-typst-image-{}", std::process::id()));
    let input = base.join("input");
    std::fs::create_dir_all(&input).unwrap();
    let sentinel = base.join("private.svg");
    std::fs::write(&sentinel, "private image bytes\n").unwrap();
    let before = std::fs::read(&sentinel).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: input.clone(),
        allowed_roots: vec![input],
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("typst").unwrap();
    let document = reader
        .read(
            b"#image(\"../private.svg\")",
            &FormatOptions::default(),
            &mut context,
        )
        .unwrap();
    // The reference converter keeps the path as well; nothing is embedded.
    assert!(document.media.is_empty());
    let folio_core::model::Block::Para(inlines) = &document.blocks[0] else {
        panic!("image should be in a paragraph");
    };
    let folio_core::model::Inline::Image(_, _, target) = &inlines[0] else {
        panic!("expected image inline");
    };
    assert_eq!(target.url, "../private.svg");
    assert_eq!(std::fs::read(&sentinel).unwrap(), before);
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn source_size_and_syntax_depth_limits_fail_cleanly() {
    let oversized = vec![b'x'; 1024 * 1024 + 1];
    let error = read_json(&oversized).unwrap_err();
    assert!(error.contains("1 MiB reader limit"), "{error}");

    let nested = format!("#{}1{}", "f(".repeat(600), ")".repeat(600));
    let error = read_json(nested.as_bytes()).unwrap_err();
    assert!(error.contains("512-level"), "{error}");
}

#[test]
fn hostile_programs_stop_at_a_limit() {
    let loops = |body: &str| format!("#let a = (1,); #let c = [x]; #let s = \"x\"; #{{ {body} }}");
    for source in [
        "#while true {}".to_owned(),
        "#let f(x) = f(x); #f(1)".to_owned(),
        "#let f(x) = eval(\"f(1)\", scope: (f: f)); #f(1)".to_owned(),
        loops("for i in range(60) { a = (a, a) }; a"),
        loops("for i in range(60) { a = (a, a) }; repr(a).len()"),
        loops("for i in range(60) { c = box(c + c) }; c"),
        loops("for i in range(60) { s = s + s }; s"),
        loops("for i in range(100000) { a = (a,) }; a"),
        loops("for i in range(100000) { let g = a; a = () => g }; type(a)"),
        "#(\"a\" * 100000000000)".to_owned(),
        "#range(100000000000)".to_owned(),
        "#table(columns: 100000000000, [a])".to_owned(),
        "#regex(\"(((a{1000}){1000}){1000})\")".to_owned(),
        "[".repeat(1_000_000),
        "*_".repeat(500_000),
        "- ".repeat(500_000),
        format!("${}x$", "x^".repeat(400_000)),
        format!("#(1{})", "+1".repeat(400_000)),
        format!("#({}true)", "not ".repeat(200_000)),
        format!("#{}{}", "(".repeat(2000), ")".repeat(2000)),
    ] {
        let start: String = source.chars().take(60).collect();
        assert!(read_json(source.as_bytes()).is_err(), "{start}");
    }
}

#[test]
fn recursion_and_long_loops_within_the_limits_work() {
    let source = "#let f(n) = if n == 0 { 0 } else { n + f(n - 1) }
#f(100) #{ let n = 0; for i in range(5000) { n += i }; n }";
    let document = read_document(source.as_bytes(), &FormatOptions::default()).unwrap();
    let shown = format!("{:?}", document.blocks);
    assert!(
        shown.contains("5050") && shown.contains("12497500"),
        "{shown}"
    );
}

#[test]
fn accepted_extensions_are_recognized() {
    for name in [
        "ascii_identifiers",
        "auto_identifiers",
        "citations",
        "east_asian_line_breaks",
        "gfm_auto_identifiers",
        "smart",
    ] {
        assert!(accepts(Direction::Input, "typst", name), "{name}");
    }
}
