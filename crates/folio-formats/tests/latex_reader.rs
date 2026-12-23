use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;
use std::path::Path;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/latex/reader");

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap()
}

fn options(extension: Option<(&str, bool)>) -> FormatOptions {
    FormatOptions {
        extensions: extension
            .map(|(name, enabled)| {
                vec![ExtensionOverride {
                    name: name.to_owned(),
                    enabled,
                }]
            })
            .unwrap_or_default(),
        ..FormatOptions::default()
    }
}

fn read(name: &str, options: &FormatOptions) -> Result<Value, String> {
    let source = std::fs::read(Path::new(FIXTURES).join(format!("{name}.tex")))
        .map_err(|error| error.to_string())?;
    read_source(&source, options)
}

fn read_source(source: &[u8], options: &FormatOptions) -> Result<Value, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry
        .reader("latex")
        .map_err(|error| error.to_string())?;
    let document = reader
        .read(source, options, &mut context())
        .map_err(|error| error.to_string())?;
    serde_json::from_slice(&folio_formats::json::encode(&document).unwrap())
        .map_err(|error| error.to_string())
}

fn expected(name: &str) -> Value {
    let bytes = std::fs::read(Path::new(FIXTURES).join(format!("{name}.expected.json"))).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn latex_reader_fixtures_match_pinned_reference_json() {
    for name in ["empty", "minimal", "ordinary", "whitespace", "comments"] {
        assert_eq!(
            read(name, &options(None)).unwrap(),
            expected(name),
            "{name} differs"
        );
    }
    assert_eq!(
        read("required", &options(None)).unwrap(),
        expected("required"),
        "required differs"
    );
}

#[test]
fn latex_reader_areas_match_pinned_reference_json() {
    for name in [
        "structure",
        "inlines",
        "macros",
        "tables",
        "lists",
        "floats",
        "code",
        "citations",
    ] {
        assert_eq!(
            read(name, &options(None)).unwrap(),
            expected(name),
            "{name} differs"
        );
    }
    assert_eq!(
        read("raw-tex", &options(Some(("raw_tex", true)))).unwrap(),
        expected("raw-tex"),
    );
}

#[test]
fn commands_with_a_stream_number_are_skipped() {
    let document = read_source(br"a \write18{ls} b \write{x} c", &options(None)).unwrap();
    let text = document["blocks"].to_string();
    assert!(!text.contains("ls") && !text.contains("18"), "{text}");
    assert_eq!(document["blocks"].as_array().unwrap().len(), 3);
}

#[test]
fn hostile_latex_stays_within_quotas() {
    let laughs = (b'b'..=b'j')
        .map(|name| {
            let inner = format!("\\{}", char::from(name - 1)).repeat(10);
            format!("\\def\\{}{{{inner}}}", char::from(name))
        })
        .collect::<String>();
    for (source, expected) in [
        ("{".repeat(100_000), "nesting exceeds"),
        ("\\begin{quote}".repeat(5_000), "nesting exceeds"),
        (
            format!("\\def\\a{{x}}{laughs}\\j"),
            "macro expansion exceeds",
        ),
        (
            "\\def\\f#1{\\f{#1#1}}\\f x".to_owned(),
            "macro expansion exceeds",
        ),
        (
            format!(
                "\\begin{{tabular}}{{*{{900}}{{l}}}}{}\\end{{tabular}}",
                "\\\\".repeat(5_000)
            ),
            "tables exceed",
        ),
    ] {
        let error = read_source(source.as_bytes(), &options(None)).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    for source in [
        "\\iffalse ".repeat(5_000),
        "\\foo".repeat(20_000),
        "\\begin{tabular}{Q}".repeat(20) + &"\\end{tabular}".repeat(20),
        "\\footnotetext[1]{\\footnotemark[1]}\\footnotemark[1]".to_owned(),
        "\\begin{tabular}{ll}\\multirow{999999999}{*}{x}&a\\end{tabular}".to_owned(),
    ] {
        read_source(source.as_bytes(), &options(None)).unwrap();
    }
}

#[test]
fn latex_verbatim_tab_options_match_pinned_reference() {
    let source = std::fs::read(Path::new(FIXTURES).join("tab-stop.tex")).unwrap();
    let options = [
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
                tab_stop: Some(2),
                preserve_tabs: false,
                ..FormatOptions::default()
            },
            "preserve-false-stop-2",
        ),
    ];
    for (options, expected_case) in options {
        assert_eq!(
            read_source(&source, &options).unwrap(),
            expected(&format!("tab-stop.{expected_case}")),
            "{expected_case} differs",
        );
    }
    assert!(
        read_source(
            &source,
            &FormatOptions {
                tab_stop: Some(0),
                ..FormatOptions::default()
            }
        )
        .unwrap_err()
        .contains("tab stop must be greater than zero")
    );
}

#[test]
fn auto_identifier_and_smart_extensions_match_reference() {
    assert_eq!(
        read("ordinary", &options(Some(("auto_identifiers", false)))).unwrap(),
        expected("ordinary.ids-off"),
    );
    assert_eq!(read("smart", &options(None)).unwrap(), expected("smart"));
    assert_eq!(
        read("smart", &options(Some(("smart", false)))).unwrap(),
        expected("smart.off"),
    );
}

#[test]
fn raw_tex_extension_matches_reference_on_and_off() {
    assert_eq!(
        read("required", &options(Some(("raw_tex", true)))).unwrap(),
        expected("required.raw-on"),
    );
    assert_eq!(
        read("required", &options(Some(("raw_tex", false)))).unwrap(),
        expected("required.raw-off"),
    );
}

#[test]
fn latex_macros_extension_matches_reference_on_and_off() {
    assert_eq!(
        read("required", &options(Some(("latex_macros", true)))).unwrap(),
        expected("required.macros-on"),
    );
    assert_eq!(
        read("required", &options(Some(("latex_macros", false)))).unwrap(),
        expected("required.macros-off"),
    );
}

#[test]
fn local_images_are_embedded_only_from_granted_roots() {
    let base = Path::new(FIXTURES);
    let source = std::fs::read(base.join("image.tex")).unwrap();
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("latex").unwrap();
    let mut granted = ConversionContext::new(ResourceOptions {
        input_base: base.to_owned(),
        allowed_roots: vec![base.to_owned()],
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: Some(base.join("image.tex").display().to_string()),
    })
    .unwrap();
    let document = reader
        .read(&source, &FormatOptions::default(), &mut granted)
        .unwrap();
    assert_eq!(document.media.len(), 1);
    assert_eq!(document.media_references.len(), 1);
    assert_eq!(
        serde_json::from_slice::<Value>(&folio_formats::json::encode(&document).unwrap()).unwrap(),
        expected("image"),
    );

    let document = reader
        .read(&source, &FormatOptions::default(), &mut context())
        .unwrap();
    assert_eq!(document.media.len(), 0);
    assert_eq!(
        serde_json::from_slice::<Value>(&folio_formats::json::encode(&document).unwrap()).unwrap(),
        expected("image"),
    );
}

#[test]
fn every_fixture_prefix_returns_or_errors_without_panicking() {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("latex").unwrap();
    for name in [
        "minimal",
        "ordinary",
        "required",
        "smart",
        "image",
        "comments",
        "truncated",
        "structure",
        "inlines",
        "macros",
        "tables",
        "floats",
    ] {
        let source = std::fs::read(Path::new(FIXTURES).join(format!("{name}.tex"))).unwrap();
        let step = 1 + source.len() / 400;
        for end in (0..=source.len()).step_by(step) {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                reader.read(&source[..end], &FormatOptions::default(), &mut context())
            }));
            assert!(result.is_ok(), "panic for {name}.tex prefix {end}");
        }
    }
}

#[test]
fn source_and_macro_expansion_quotas_are_enforced() {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("latex").unwrap();
    let oversized = vec![b'x'; 8 * 1024 * 1024 + 1];
    let error = reader
        .read(&oversized, &FormatOptions::default(), &mut context())
        .unwrap_err()
        .to_string();
    assert!(error.contains("byte limit"), "{error}");

    let recursive = br"\newcommand{\spin}{\spin}
\spin";
    let error = reader
        .read(recursive, &FormatOptions::default(), &mut context())
        .unwrap_err()
        .to_string();
    assert!(error.contains("nesting exceeds"), "{error}");
}

#[test]
fn malformed_input_fails_and_missing_includes_warn() {
    let error = read("truncated", &options(None)).unwrap_err();
    assert!(error.contains("unexpected end of input"), "{error}");
    let source = std::fs::read(Path::new(FIXTURES).join("unresolved-input.tex")).unwrap();
    let mut context = context();
    let document = FormatRegistry::builtins()
        .reader("latex")
        .unwrap()
        .read(&source, &FormatOptions::default(), &mut context)
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&folio_formats::json::encode(&document).unwrap()).unwrap(),
        expected("unresolved-input"),
    );
    let warnings = context.take_warnings();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].message.contains("missing-fragment.tex"));
}
