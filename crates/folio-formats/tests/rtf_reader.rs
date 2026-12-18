use folio_core::model::{Block, Inline};
use folio_formats::registry::{Direction, ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::{Path, PathBuf};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/rtf/reader");
const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0b, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x00, 0x02, 0x00,
    0x00, 0x05, 0x00, 0x01, 0xa5, 0xf6, 0x45, 0x40, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44,
    0xae, 0x42, 0x60, 0x82,
];

fn read(name: &str, extensions: &[(&str, bool)]) -> folio_core::model::Document {
    let registry = FormatRegistry::builtins();
    let options = FormatOptions {
        extensions: extensions
            .iter()
            .map(|(name, enabled)| ExtensionOverride {
                name: (*name).to_owned(),
                enabled: *enabled,
            })
            .collect(),
        ..FormatOptions::default()
    };
    registry
        .validate_options(Direction::Input, "rtf", &options)
        .unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from(FIXTURES),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    registry
        .reader("rtf")
        .unwrap()
        .read(&fixture(name), &options, &mut context)
        .unwrap()
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

fn reference(name: &str) -> folio_core::model::Document {
    folio_formats::json::decode(&fixture(name)).unwrap()
}

#[test]
fn reference_probes_match_pandoc_314() {
    for stem in [
        "empty",
        "minimal",
        "field-guide",
        "structures",
        "east-asian",
    ] {
        let mut actual = read(&format!("{stem}.rtf"), &[]);
        actual.media_references.clear();
        actual.media = Default::default();
        assert_eq!(
            actual,
            reference(&format!("{stem}.expected.json")),
            "{stem}"
        );
    }
}

#[test]
fn literal_and_control_tabs_are_spaces_like_pandoc() {
    let document = read("tab-options.rtf", &[]);
    assert_eq!(
        document.blocks,
        vec![
            Block::Para(vec![
                Inline::Str("alpha".into()),
                Inline::Space,
                Inline::Str("beta".into()),
            ]),
            Block::Para(vec![
                Inline::Str("a".into()),
                Inline::Space,
                Inline::Str("b".into()),
            ]),
        ]
    );
}

#[test]
fn embedded_picture_is_preserved_with_a_sha256_media_digest() {
    let document = read("field-guide.rtf", &[]);
    assert_eq!(document.media.len(), 1);
    assert_eq!(document.media.total_bytes(), PIXEL.len());
    assert_eq!(document.media_references.len(), 1);
    let reference = &document.media_references[0];
    assert_eq!(
        reference.logical_path,
        "5a6639157c4cb3d7f3ff40d68476eef0110e6376.png"
    );
    let asset = document.media.get(&reference.digest).unwrap();
    assert_eq!(asset.bytes.as_ref(), PIXEL);
    assert_eq!(
        hex(&reference.digest.0),
        "6af484b8a73288a07fec730818a6de8bebce88aa915b52f66a8769bfb865f434"
    );
}

#[test]
fn east_asian_line_breaks_option_is_accepted_without_changing_hard_breaks() {
    let on = FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "east_asian_line_breaks".into(),
            enabled: true,
        }],
        ..FormatOptions::default()
    };
    let registry = FormatRegistry::builtins();
    assert!(
        registry
            .validate_options(Direction::Input, "rtf", &on)
            .is_ok()
    );
    let off = read("east-asian.rtf", &[]);
    let enabled = read("east-asian.rtf", &[("east_asian_line_breaks", true)]);
    assert_eq!(enabled, off);
    assert_eq!(enabled, reference("east-asian.extension-on.expected.json"));
}

#[test]
fn malformed_and_overdeep_groups_return_errors_without_panicking() {
    let registry = FormatRegistry::builtins();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from(FIXTURES),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let options = FormatOptions::default();
    let truncated = fixture("truncated.rtf");
    let error = registry
        .reader("rtf")
        .unwrap()
        .read(&truncated, &options, &mut context)
        .unwrap_err();
    assert!(error.message.contains("unexpected end of input"));

    let mut deep = b"{\\rtf1 ".to_vec();
    deep.extend(std::iter::repeat_n(b'{', 258));
    deep.extend(std::iter::repeat_n(b'}', 258));
    deep.push(b'}');
    let error = registry
        .reader("rtf")
        .unwrap()
        .read(&deep, &options, &mut context)
        .unwrap_err();
    assert!(error.message.contains("nesting exceeds"));
}

#[test]
fn unsupported_extensions_are_not_silently_accepted() {
    let registry = FormatRegistry::builtins();
    let options = FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "raw_tex".into(),
            enabled: true,
        }],
        ..FormatOptions::default()
    };
    assert!(
        registry
            .validate_options(Direction::Input, "rtf", &options)
            .is_err()
    );
}

#[test]
fn reader_is_only_registered_for_rtf_input() {
    let registry = FormatRegistry::builtins();
    assert!(registry.reader("rtf").is_ok());
    assert!(registry.names(Direction::Input).contains(&"rtf"));
}

#[test]
fn nested_inline_controls_keep_their_group_scope() {
    let document = read("field-guide.rtf", &[]);
    let Block::Para(inlines) = &document.blocks[0] else {
        panic!("expected first paragraph")
    };
    assert!(inlines.iter().any(|inline| matches!(inline, Inline::Strong(children) if children.iter().any(|child| matches!(child, Inline::Emph(_))))));
    assert!(
        inlines
            .iter()
            .any(|inline| matches!(inline, Inline::Str(text) if text == "reset."))
    );
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
