//! Man reader checks against pinned Pandoc 3.14 `-f man -t json` snapshots.
use folio_core::model::{Block, Document, Inline};
use folio_core::resource::{ConversionContext, ResourceOptions};
use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use std::path::{Path, PathBuf};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/roff/reader");

fn read_with(source: &[u8], extensions: Vec<ExtensionOverride>) -> Result<Document, String> {
    let registry = FormatRegistry::builtins();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from(FIXTURES),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    registry
        .reader("man")
        .unwrap()
        .read(
            source,
            &FormatOptions {
                extensions,
                ..Default::default()
            },
            &mut context,
        )
        .map_err(|error| error.to_string())
}

fn read(source: &[u8]) -> Result<Document, String> {
    read_with(source, Vec::new())
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

fn expected(name: &str) -> Document {
    folio_formats::json::decode(&fixture(name)).unwrap()
}

#[test]
fn every_pinned_snapshot_matches() {
    for (source, snapshot) in [
        ("tidewatch.1", "tidewatch.expected.json"),
        ("empty.man", "empty.expected.json"),
        ("minimal.man", "minimal.expected.json"),
        ("headings.man", "headings.expected.json"),
        ("tagged-paragraph.man", "tagged-paragraph.expected.json"),
        ("minus-hyphen.man", "minus-hyphen.expected.json"),
        ("font-escapes.man", "font-escapes.expected.json"),
        ("literal-dot.man", "literal-dot.expected.json"),
        ("code-blocks.man", "code-blocks.expected.json"),
        ("links-synopsis.man", "links-synopsis.expected.json"),
        ("requests.man", "requests.expected.json"),
        ("recovery.man", "recovery.expected.json"),
        ("tables.man", "tables.expected.json"),
    ] {
        assert_eq!(
            read(&fixture(source)).unwrap(),
            expected(snapshot),
            "{source}"
        );
    }
}

#[test]
fn auto_identifiers_extension_toggles_header_ids() {
    let source = fixture("headings.man");
    let off = read_with(
        &source,
        vec![ExtensionOverride {
            name: "auto_identifiers".into(),
            enabled: false,
        }],
    )
    .unwrap();
    assert_eq!(off, expected("headings-no-auto-identifiers.expected.json"));
    let on = read_with(
        &source,
        vec![ExtensionOverride {
            name: "auto_identifiers".into(),
            enabled: true,
        }],
    )
    .unwrap();
    assert_eq!(on, expected("headings.expected.json"));
}

#[test]
fn east_asian_line_breaks_is_accepted_and_has_no_effect() {
    let document = read_with(
        &fixture("tidewatch.1"),
        vec![ExtensionOverride {
            name: "east_asian_line_breaks".into(),
            enabled: true,
        }],
    )
    .unwrap();
    assert_eq!(document, expected("tidewatch.expected.json"));
    let registry = FormatRegistry::builtins();
    assert!(
        registry
            .validate_options(
                folio_formats::registry::Direction::Input,
                "man",
                &FormatOptions {
                    extensions: vec![ExtensionOverride {
                        name: "smart".into(),
                        enabled: true,
                    }],
                    ..Default::default()
                },
            )
            .is_err()
    );
}

#[test]
fn malformed_sources_report_the_reference_position() {
    let truncated = read(&fixture("truncated-macro.man")).unwrap_err();
    assert!(
        truncated.contains("line 7, column 1: unexpected end of input"),
        "{truncated}"
    );
    let escape = read(&fixture("bad-escape.man")).unwrap_err();
    assert!(
        escape.contains("line 3, column 6: unexpected 'f'"),
        "{escape}"
    );
}

#[test]
fn hostile_inputs_never_panic() {
    let mut inputs: Vec<Vec<u8>> = vec![
        b"\\".to_vec(),
        b"\\(".to_vec(),
        b"\\[".to_vec(),
        b"\\*".to_vec(),
        b"\\*(".to_vec(),
        b"\\f".to_vec(),
        b".if".to_vec(),
        b".if n".to_vec(),
        b".if n \\{".to_vec(),
        b".ie t\n.el".to_vec(),
        b".de".to_vec(),
        b".ds".to_vec(),
        b".TP".to_vec(),
        b".TP\n.TQ\n.TQ".to_vec(),
        b".IP \\(bu\n.IP\n.IP".to_vec(),
        b".UR\n.UE".to_vec(),
        b".MT".to_vec(),
        b".OP".to_vec(),
        b"\xff\xfe latin-1 bytes".to_vec(),
        b"\xef\xbb\xbf.SH BOM\r\ntext\r\n".to_vec(),
        ".RS\n".repeat(5000).into_bytes(),
        ".TP\nt\n".repeat(5000).into_bytes(),
    ];
    // A macro that doubles itself is bounded by the expansion budget.
    inputs.push(b".de A\n.A\n.A\n..\n.A\n".to_vec());
    // A string reread after `\&` that names itself; the reference never
    // terminates on this input.
    inputs.push(b".ds A \\[rs]&\\[rs]*A\n\\&\\*A z\n".to_vec());
    for input in inputs {
        let result = std::panic::catch_unwind(|| read(&input));
        assert!(result.is_ok(), "panicked on {input:?}");
    }
}

/// Read `page.1` of a directory that alone may be read.
fn read_page(root: &Path) -> (Result<Document, String>, Vec<String>) {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: root.to_owned(),
        allowed_roots: vec![root.to_owned()],
        search_paths: vec![],
        quotas: Default::default(),
        source: Some(root.join("page.1").display().to_string()),
    })
    .unwrap();
    let source = std::fs::read(root.join("page.1")).unwrap();
    let document = FormatRegistry::builtins()
        .reader("man")
        .unwrap()
        .read(&source, &FormatOptions::default(), &mut context)
        .map_err(|error| error.to_string());
    let warnings = context.take_warnings();
    (document, warnings.iter().map(ToString::to_string).collect())
}

fn pages(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("folioforge-man-{name}-{}", std::process::id()));
    std::fs::create_dir_all(root.join("man")).unwrap();
    for (path, text) in files {
        std::fs::write(root.join("man").join(path), text).unwrap();
    }
    root
}

#[test]
fn includes_read_only_the_allowed_directories() {
    let root = pages("denied", &[("inside.1", "inside")]);
    let secret = root.join("secret.1");
    std::fs::write(&secret, "secret").unwrap();
    #[cfg(unix)]
    {
        let link = root.join("man/link.1");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&secret, link).unwrap();
    }
    let targets = [
        "../secret.1".to_owned(),
        // A backslash starts an escape in a man page.
        secret.display().to_string().replace('\\', "/"),
        #[cfg(unix)]
        "link.1".to_owned(),
    ];
    for target in targets {
        let page = format!(".so {target}\n.so inside.1\n");
        std::fs::write(root.join("man/page.1"), page).unwrap();
        let (document, warnings) = read_page(&root.join("man"));
        assert_eq!(
            document.unwrap().blocks,
            vec![Block::Para(vec![Inline::Str("inside".into())])],
            "{target}"
        );
        assert_eq!(warnings.len(), 1, "{target}");
        assert!(
            warnings[0].starts_with(&format!("Could not load include file {target} at ")),
            "{warnings:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn includes_that_never_end_are_errors() {
    for (name, page, other, message) in [
        ("self", "a\n.so page.1\n", "", "includes itself"),
        ("last", ".so other.1", ".so other.1", "includes itself"),
        (
            "pair",
            ".so other.1\n",
            "b\n.so page.1\n",
            "includes itself",
        ),
        (
            "macro",
            ".de A\n.so other.1\n..\n",
            ".so page.1\n",
            "includes itself",
        ),
        (
            "cell",
            ".TS\nl l.\nT{\n.so page.1\nT}\tb\n.TE\n",
            "",
            "includes itself",
        ),
    ] {
        let root = pages(name, &[("page.1", page), ("other.1", other)]);
        let error = read_page(&root.join("man")).0.unwrap_err();
        assert!(error.contains(message), "{name}: {error}");
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn includes_have_limits_for_depth_and_repetition() {
    let names: Vec<String> = (0..20).map(|level| format!("{level}.1")).collect();
    let texts: Vec<String> = (1..21).map(|level| format!(".so {level}.1\nx\n")).collect();
    let mut files: Vec<(&str, &str)> = names
        .iter()
        .map(String::as_str)
        .zip(texts.iter().map(String::as_str))
        .collect();
    files.push(("page.1", ".so 0.1\n"));
    let root = pages("deep", &files);
    let error = read_page(&root.join("man")).0.unwrap_err();
    assert!(error.contains("nested too deeply"), "{error}");
    std::fs::remove_dir_all(root).unwrap();

    // Each level has eight times the text.
    let texts: Vec<String> = (1..13)
        .map(|level| format!(".so {level}.1\n").repeat(8))
        .collect();
    let mut files: Vec<(&str, &str)> = names
        .iter()
        .map(String::as_str)
        .zip(texts.iter().map(String::as_str))
        .collect();
    files.push(("12.1", "some text\n"));
    files.push(("page.1", ".so 0.1\n"));
    let root = pages("wide", &files);
    let started = std::time::Instant::now();
    assert!(read_page(&root.join("man")).0.is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    std::fs::remove_dir_all(root).unwrap();
}
