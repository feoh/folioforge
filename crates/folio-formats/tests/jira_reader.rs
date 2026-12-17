use folio_core::model::{Block, Inline};
use folio_formats::jira::{self, JiraReader};
use folio_formats::json;
use folio_formats::registry::{
    Direction, ExtensionOverride, FormatOptions, FormatRegistry, Reader,
};
use folio_formats::{ConversionContext, ResourceOptions};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

/// Every hand-authored probe, pinned to the checksum-verified Pandoc 3.14 output.
const FIXTURES: &[&str] = &[
    "h2-heading",
    "code-block",
    "labeled-link",
    "table-header",
    "link-adjacent-markup",
    "empty-list-item",
    "nested",
    "incident-ticket",
    "minimal",
    "empty",
    "truncated",
    "ambiguous-inline",
    "east-asian",
    "embedded-image",
];

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/compat/jira/reader")
}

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

fn read_with(source: &[u8], options: &FormatOptions) -> folio_core::model::Document {
    JiraReader
        .read(source, options, &mut new_context())
        .unwrap()
}

fn as_json(document: &folio_core::model::Document) -> serde_json::Value {
    serde_json::from_slice(&json::encode(document).unwrap()).unwrap()
}

fn expected(name: &str) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(fixture_dir().join(name)).unwrap()).unwrap()
}

#[test]
fn pinned_probes_match_full_reference_trees() {
    for fixture in FIXTURES {
        let source = std::fs::read(fixture_dir().join(format!("{fixture}.jira"))).unwrap();
        let document = read_with(&source, &FormatOptions::default());
        assert_eq!(
            as_json(&document),
            expected(&format!("{fixture}.expected.json")),
            "{fixture} diverged from its Pandoc 3.14 tree"
        );
    }
}

#[test]
fn tab_options_match_pandoc_314_for_code_and_inline_content() {
    let code = "{code}\n\tX\n{code}\n";
    for (tab_stop, preserve_tabs, expected_text) in [
        (Some(2), false, "  X\n"),
        (Some(8), false, "        X\n"),
        (Some(4), true, "\tX\n"),
    ] {
        let options = FormatOptions {
            tab_stop,
            preserve_tabs,
            ..FormatOptions::default()
        };
        let document = read_with(code.as_bytes(), &options);
        assert_eq!(
            as_json(&document)["blocks"][0],
            serde_json::json!({"t":"CodeBlock","c":[["",["java"],[]],expected_text]})
        );
    }

    let preserve = FormatOptions {
        preserve_tabs: true,
        ..FormatOptions::default()
    };
    assert_eq!(
        as_json(&read_with(b"A\tB\n", &FormatOptions::default()))["blocks"][0],
        serde_json::json!({"t":"Para","c":[{"t":"Str","c":"A"},{"t":"Space"},{"t":"Str","c":"B"}]})
    );
    assert_eq!(
        as_json(&read_with(b"A\tB\n", &preserve))["blocks"][0],
        serde_json::json!({"t":"Para","c":[{"t":"Str","c":"A\tB"}]})
    );
}

#[test]
fn east_asian_line_breaks_on_and_off_match_reference() {
    let source = std::fs::read(fixture_dir().join("east-asian.jira")).unwrap();
    for (enabled, pinned) in [
        (false, "east-asian.expected.json"),
        (true, "east-asian.on.expected.json"),
    ] {
        let options = FormatOptions {
            extensions: vec![ExtensionOverride {
                name: "east_asian_line_breaks".into(),
                enabled,
            }],
            ..FormatOptions::default()
        };
        assert_eq!(as_json(&read_with(&source, &options)), expected(pinned));
    }
    // Jira newlines are hard breaks, so the extension has nothing to drop.
    assert_eq!(
        expected("east-asian.expected.json"),
        expected("east-asian.on.expected.json")
    );
}

#[test]
fn registry_advertises_the_reader_and_its_only_extension() {
    let registry = FormatRegistry::builtins();
    assert!(registry.names(Direction::Input).contains(&"jira"));
    assert!(registry.reader("jira").is_ok());
    assert!(registry.writer("jira").is_ok());
    let with = |name: &str| FormatOptions {
        extensions: vec![ExtensionOverride {
            name: name.into(),
            enabled: true,
        }],
        ..FormatOptions::default()
    };
    assert!(
        registry
            .validate_options(Direction::Input, "jira", &with("east_asian_line_breaks"))
            .is_ok()
    );
    assert!(
        registry
            .validate_options(Direction::Input, "jira", &with("smart"))
            .is_err()
    );
}

#[test]
fn embedded_images_are_stored_by_digest_and_remote_images_stay_references() {
    let source = std::fs::read(fixture_dir().join("embedded-image.jira")).unwrap();
    let document = read_with(&source, &FormatOptions::default());
    assert_eq!(document.media_references.len(), 1);
    let reference = &document.media_references[0];
    let asset = document.media.get(&reference.digest).unwrap();
    assert!(asset.logical_paths.contains(&reference.logical_path));
    let decoded: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    assert_eq!(&*asset.bytes, decoded);
    let digest: [u8; 32] = Sha256::digest(decoded).into();
    assert_eq!(reference.digest.0, digest);
    assert_eq!(asset.media_type.as_deref(), Some("image/png"));
    // The AST keeps both targets as written, as Pandoc does.
    let Block::Para(inlines) = &document.blocks[0] else {
        panic!("expected a paragraph");
    };
    let targets: Vec<&str> = inlines
        .iter()
        .filter_map(|inline| match inline {
            Inline::Image(_, _, target) => Some(target.url.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        targets,
        [
            "data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==",
            "https://example.test/remote.png"
        ]
    );
}

#[test]
fn link_targets_are_kept_apart_from_visible_labels() {
    let document =
        jira::read("[*label* text|https://example.test/a?b=1] [mailto:ops@example.test]");
    let Block::Para(inlines) = &document.blocks[0] else {
        panic!("expected a paragraph");
    };
    let Inline::Link(_, label, target) = &inlines[0] else {
        panic!("expected a labeled link");
    };
    assert_eq!(target.url, "https://example.test/a?b=1");
    assert!(matches!(label[0], Inline::Strong(_)));
    let Inline::Link(_, label, target) = &inlines[2] else {
        panic!("expected a mail link");
    };
    assert_eq!(target.url, "mailto:ops@example.test");
    assert_eq!(label, &[Inline::Str("ops@example.test".into())]);
}

#[test]
fn hostile_inputs_finish_without_panicking() {
    let deep = 1_000;
    let inputs = [
        format!("{} x", "*".repeat(deep)),
        "{quote}\n".repeat(deep),
        "{panel}\n".repeat(deep) + "x\n" + &"{panel}\n".repeat(deep),
        "{color:red}".repeat(deep) + "x" + &"{color}".repeat(deep),
        "*a _b -c +d ^e ~f ".repeat(deep),
        "[".repeat(deep) + "]",
        "|".repeat(deep) + "\n",
        "{{".repeat(deep) + "}}",
        "{code}\n".to_owned(),
        "\u{FEFF}h2. bom\r\n* crlf\r\n".to_owned(),
    ];
    // A 2 MiB stack (Rust's default for spawned threads) must suffice for the
    // reader's nesting limit, even in debug builds.
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            for input in &inputs {
                let started = std::time::Instant::now();
                let _ = jira::read(input);
                assert!(started.elapsed() < std::time::Duration::from_secs(20));
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
