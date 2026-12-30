use folio_core::model::{ContentDigest, Document, MediaStore};
use folio_formats::extensions::accepts;
use folio_formats::registry::Direction;
use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const FIXTURES: &str = "tests/compat/ipynb/reader";
const PNG_SHA256: &str = "317484d18bf5f917cf8c9a6c2bc037984b059ba742a2daff784a7a4176c3de88";

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

fn read(name: &str, extensions: &[(&str, bool)]) -> Document {
    let overrides = extensions
        .iter()
        .map(|(name, enabled)| ExtensionOverride {
            name: (*name).to_owned(),
            enabled: *enabled,
        })
        .collect();
    read_with_options(
        name,
        FormatOptions {
            extensions: overrides,
            ..FormatOptions::default()
        },
    )
}

fn read_with_options(name: &str, options: FormatOptions) -> Document {
    let source = std::fs::read(format!("{FIXTURES}/{name}")).unwrap();
    FormatRegistry::builtins()
        .reader("ipynb")
        .unwrap()
        .read(&source, &options, &mut context())
        .unwrap()
}

fn reference(name: &str) -> Document {
    folio_formats::json::decode(&std::fs::read(format!("{FIXTURES}/{name}")).unwrap()).unwrap()
}

fn without_media(mut document: Document) -> Document {
    document.media = MediaStore::default();
    document.media_references.clear();
    document
}

#[test]
fn reference_probes_match_pandoc_314() {
    for (input, expected) in [
        ("empty.ipynb", "empty.expected.json"),
        ("minimal.ipynb", "minimal.expected.json"),
        ("field-notes.ipynb", "field-notes.expected.json"),
        ("mime-priority.ipynb", "mime-priority.expected.json"),
        ("extensions.ipynb", "extensions.expected.json"),
        ("attachments.ipynb", "attachments.expected.json"),
        ("metadata.ipynb", "metadata.expected.json"),
        ("outputs.ipynb", "outputs.expected.json"),
        ("raw-formats.ipynb", "raw-formats.expected.json"),
        ("format-3.ipynb", "format-3.expected.json"),
        (
            "language-precedence.ipynb",
            "language-precedence.expected.json",
        ),
    ] {
        assert_eq!(
            without_media(read(input, &[])),
            reference(expected),
            "{input}"
        );
    }
}

#[test]
fn markdown_cell_tab_options_match_pandoc_314_without_changing_code_cells() {
    for (options, expected) in [
        (
            FormatOptions::default(),
            "tab-options.default.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(2),
                ..FormatOptions::default()
            },
            "tab-options.stop-2.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                ..FormatOptions::default()
            },
            "tab-options.stop-8.expected.json",
        ),
        (
            FormatOptions {
                preserve_tabs: true,
                ..FormatOptions::default()
            },
            "tab-options.preserve.expected.json",
        ),
        (
            FormatOptions {
                tab_stop: Some(8),
                preserve_tabs: false,
                ..FormatOptions::default()
            },
            "tab-options.preserve-false-stop-8.expected.json",
        ),
    ] {
        assert_eq!(
            without_media(read_with_options("tab-options.ipynb", options)),
            reference(expected),
            "{expected}"
        );
    }
}

#[test]
fn invalid_tab_stops_are_rejected_by_the_direct_ipynb_reader_api() {
    let source = std::fs::read(format!("{FIXTURES}/tab-options.ipynb")).unwrap();
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("ipynb").unwrap();
    for (tab_stop, expected) in [
        (0, "tab stop must be greater than zero"),
        (
            usize::MAX,
            "expanded markdown input exceeds the 128 MiB source limit",
        ),
    ] {
        let error = reader
            .read(
                &source,
                &FormatOptions {
                    tab_stop: Some(tab_stop),
                    ..FormatOptions::default()
                },
                &mut context(),
            )
            .unwrap_err();
        assert!(error.message.contains(expected), "{tab_stop}: {error}");
    }
}

#[test]
fn notebook_attachments_and_mime_images_are_kept_with_sha256_media() {
    let document = read("field-notes.ipynb", &[]);
    assert_eq!(document.media_references.len(), 2);
    assert_eq!(document.media.len(), 1);
    let mut references = document
        .media_references
        .iter()
        .map(|reference| (reference.logical_path.as_str(), reference.digest))
        .collect::<Vec<_>>();
    references.sort_by_key(|reference| reference.0);
    assert_eq!(
        references,
        [
            (
                "4e2f15615d4a2b1b1a6f931e8aab3b16994b4926.png",
                ContentDigest(hex_to_bytes(PNG_SHA256))
            ),
            (
                "field-notes-chart.png",
                ContentDigest(hex_to_bytes(PNG_SHA256))
            ),
        ]
    );
    let asset = document.media.get(&references[0].1).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(asset.bytes.as_ref())),
        PNG_SHA256
    );
    assert!(
        asset
            .logical_paths
            .contains(&"field-notes-chart.png".into())
    );
}

#[test]
fn markdown_extensions_are_projected_for_cells_and_unknown_overrides_fail() {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("ipynb").unwrap();
    assert!(accepts(Direction::Input, "ipynb", "hard_line_breaks"));
    assert!(!accepts(Direction::Input, "ipynb", "not_a_real_extension"));
    assert_eq!(
        read("extensions.ipynb", &[("hard_line_breaks", true)]),
        reference("extensions.hard-line-breaks.expected.json")
    );
    let source = std::fs::read(format!("{FIXTURES}/minimal.ipynb")).unwrap();
    let result = reader.read(
        &source,
        &FormatOptions {
            extensions: vec![ExtensionOverride {
                name: "not_a_real_extension".into(),
                enabled: true,
            }],
            ..FormatOptions::default()
        },
        &mut context(),
    );
    assert!(result.is_err());
}

#[test]
fn malformed_notebook_is_rejected_without_panicking() {
    let source = std::fs::read(format!("{FIXTURES}/truncated.ipynb")).unwrap();
    let result = FormatRegistry::builtins().reader("ipynb").unwrap().read(
        &source,
        &FormatOptions::default(),
        &mut context(),
    );
    assert!(result.is_err());
}

fn hex_to_bytes(value: &str) -> [u8; 32] {
    let mut bytes = [0; 32];
    for (index, pair) in value.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        bytes[index] = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    }
    bytes
}
