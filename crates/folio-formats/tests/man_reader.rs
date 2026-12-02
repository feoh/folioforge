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

#[test]
fn reader_never_opens_included_files() {
    let document = read(b".so tidewatch.1\nafter\n").unwrap();
    assert_eq!(
        document.blocks,
        vec![Block::Para(vec![Inline::Str("after".into())])]
    );
}
