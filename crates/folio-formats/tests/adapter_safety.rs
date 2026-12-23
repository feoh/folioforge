//! Bounded native-path probes for every registered adapter. These tests do not
//! invoke external renderers (the PDF writer is intentionally excluded).
use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::registry::{BufferedOutput, Direction, FormatOptions, FormatRegistry};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static SCRATCH_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir();
        for _ in 0..100 {
            let sequence = SCRATCH_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!(
                "folioforge-adapter-safety-{}-{sequence}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create scratch directory: {error}"),
            }
        }
        panic!("could not allocate unique scratch directory");
    }

    fn context(&self) -> ConversionContext {
        self.context_with_quotas(ResourceQuotas {
            max_input_bytes: 64 * 1024,
            max_resource_bytes: 64 * 1024,
            max_total_bytes: 128 * 1024,
            max_resources: 16,
            max_nodes: 4096,
            max_depth: 64,
            max_elapsed: Duration::from_secs(2),
        })
    }

    fn context_with_quotas(&self, quotas: ResourceQuotas) -> ConversionContext {
        ConversionContext::new(ResourceOptions {
            input_base: self.0.clone(),
            allowed_roots: vec![self.0.clone()],
            search_paths: Vec::new(),
            quotas,
            source: Some("generated safety probe".into()),
        })
        .expect("valid context")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A fixed-seed, bounded corpus keeps this check deterministic in normal CI;
/// adding a reader registration automatically adds its outcome to the report.
#[test]
fn scratch_directories_are_unique_and_independently_cleaned() {
    let first = Scratch::new();
    let second = Scratch::new();
    assert_ne!(first.0, second.0);
    let second_path = second.0.clone();
    drop(first);
    assert!(second_path.is_dir());
}

#[test]
fn registered_readers_handle_bounded_malformed_and_generated_inputs() {
    let registry = FormatRegistry::builtins();
    let scratch = Scratch::new();
    let mut cases: Vec<(String, Vec<u8>)> = vec![
        ("empty".into(), Vec::new()),
        ("malformed-text".into(), b"\0\xff malformed".to_vec()),
        ("malformed-json".into(), b"{ definitely not json".to_vec()),
        ("malformed-xml".into(), b"<root><broken></root>".to_vec()),
        (
            "invalid-offsets".into(),
            b"\xff\xff\xff\xff\x00\x00\x00\x00\xfe\xff\xff\xff".to_vec(),
        ),
        (
            "archive-and-path-edges".into(),
            b"PK\x03\x04../../outside/\0[link](file:///etc/passwd)".to_vec(),
        ),
        (
            "active-input-path".into(),
            b"\\begin{document}\n\\input{/etc/passwd}\n".to_vec(),
        ),
        (
            "unterminated-remote-link".into(),
            b"[unterminated](https://example.invalid/\n\n<not-xml>".to_vec(),
        ),
    ];
    for depth in [1, 2, 4, 8, 16, 32, 64] {
        let mut input = Vec::with_capacity(depth * depth + depth * 4);
        for level in 0..depth {
            input.extend(std::iter::repeat_n(b' ', level * 2));
            input.extend_from_slice(b"- nested item\n");
        }
        cases.push((format!("nested-list-depth-{depth}"), input));
    }
    let oversized_media = format!(
        "![oversize](data:application/octet-stream;base64,{})",
        "A".repeat(90 * 1024)
    );
    cases.push(("oversize-media".into(), oversized_media.into_bytes()));
    let mut outcomes = Vec::new();
    for name in registry.names(Direction::Input) {
        let reader = registry.reader(name).expect("listed reader is registered");
        let mut completed = 0;
        let mut accepted = 0;
        let mut rejected = 0;
        for (case_name, input) in &cases {
            // Each invocation gets fresh quotas and state; adapters may accept or
            // reject arbitrary bytes, but must return a structured result.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                reader.read(input, &FormatOptions::default(), &mut scratch.context())
            }));
            match result {
                Ok(Ok(_document)) => accepted += 1,
                Ok(Err(_error)) => rejected += 1,
                Err(_) => {
                    outcomes.push(format!("reader {name}: panicked on case {case_name}"));
                    break;
                }
            }
            completed += 1;
        }
        if completed == cases.len() {
            outcomes.push(format!(
                "reader {name}: completed {completed} bounded inputs ({accepted} accepted, {rejected} rejected)"
            ));
        }
    }
    let failures: Vec<_> = outcomes
        .iter()
        .filter(|line| line.contains("panicked"))
        .cloned()
        .collect();
    assert!(
        failures.is_empty(),
        "adapter outcomes:\n{}",
        outcomes.join("\n")
    );
    eprintln!("reader safety outcomes:\n{}", outcomes.join("\n"));
}

#[test]
fn every_registered_reader_rejects_input_over_its_byte_quota_before_dispatch() {
    let registry = FormatRegistry::builtins();
    let scratch = Scratch::new();
    let input = b"x";
    let quotas = ResourceQuotas {
        max_input_bytes: 0,
        ..ResourceQuotas::default()
    };

    for name in registry.names(Direction::Input) {
        let reader = registry.reader(name).expect("listed reader is registered");
        let error = reader
            .read(
                input,
                &FormatOptions::default(),
                &mut scratch.context_with_quotas(quotas),
            )
            .unwrap_err();
        assert!(
            error.message.contains("input byte limit exceeded"),
            "registered reader {name} did not reject over-quota input before dispatch: {error}"
        );
    }
}

#[test]
fn registered_xml_reader_enforces_input_and_embedded_resource_byte_boundaries() {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader("xml").expect("XML reader is registered");
    let scratch = Scratch::new();

    let input = b"<Para><Str content=\"x\" /></Para>";
    let mut exact_input_quotas = ResourceQuotas {
        max_input_bytes: input.len() as u64,
        ..ResourceQuotas::default()
    };
    let document = reader
        .read(
            input,
            &FormatOptions::default(),
            &mut scratch.context_with_quotas(exact_input_quotas),
        )
        .expect("input exactly at its byte quota is accepted");
    assert_eq!(document.blocks.len(), 1);

    exact_input_quotas.max_input_bytes -= 1;
    assert!(
        reader
            .read(
                input,
                &FormatOptions::default(),
                &mut scratch.context_with_quotas(exact_input_quotas),
            )
            .is_err(),
        "input one byte above its quota is rejected"
    );

    let embedded = br#"<Para><Image src="data:image/png;base64,aW5saW5lLWltYWdl" title=""><Str content="image" /></Image></Para>"#;
    let mut exact_resource_quotas = ResourceQuotas {
        max_total_bytes: 12, // decoded "inline-image"
        ..ResourceQuotas::default()
    };
    let document = reader
        .read(
            embedded,
            &FormatOptions::default(),
            &mut scratch.context_with_quotas(exact_resource_quotas),
        )
        .expect("embedded resource exactly at total-byte quota is accepted");
    assert_eq!(document.media.len(), 1);

    exact_resource_quotas.max_total_bytes = 11;
    assert!(
        reader
            .read(
                embedded,
                &FormatOptions::default(),
                &mut scratch.context_with_quotas(exact_resource_quotas),
            )
            .is_err(),
        "embedded resource one byte above total-byte quota is rejected"
    );
}

#[test]
fn scratch_directory_is_removed_when_safety_probe_finishes() {
    let path;
    {
        let scratch = Scratch::new();
        path = scratch.0.clone();
        assert!(path.is_dir());
    }
    assert!(
        !path.exists(),
        "Scratch::drop removes its temporary directory"
    );
}

/// Exercise every native writer through its buffered sink. PDF is excluded:
/// that route is explicitly an external-engine interface and belongs to the
/// separate renderer validation workflow.
#[test]
fn registered_native_writers_return_structured_results_without_filesystem_sinks() {
    let registry = FormatRegistry::builtins();
    let scratch = Scratch::new();
    // Keep the generated document small and shallow: two nested Div blocks,
    // short text, and one valid 1x1 PNG asset referenced by an Image. This
    // probes structured outcomes on representative model content only; it does
    // not establish preemptive limits, memory/time bounds, or OS isolation.
    let mut document = folio_core::model::Document::empty();
    let media_path = "probe.png".to_owned();
    let media_bytes: std::sync::Arc<[u8]> = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ]
    .into();
    let media_digest = folio_core::model::ContentDigest(Sha256::digest(&media_bytes).into());
    document
        .media
        .insert(folio_core::model::MediaAsset {
            logical_paths: vec![media_path.clone()],
            digest: media_digest,
            media_type: Some("image/png".to_owned()),
            bytes: media_bytes,
        })
        .expect("generated media asset fits the document media store");
    document
        .media_references
        .push(folio_core::model::MediaReference {
            logical_path: media_path.clone(),
            digest: media_digest,
        });
    let image = folio_core::model::Inline::Image(
        folio_core::model::Attr::empty(),
        vec![folio_core::model::Inline::Str("tiny image".to_owned())],
        folio_core::model::Target {
            url: media_path,
            title: String::new(),
        },
    );
    let nested_content = folio_core::model::Block::Para(vec![
        folio_core::model::Inline::Str("bounded probe".to_owned()),
        folio_core::model::Inline::Space,
        image,
    ]);
    document.blocks.push(folio_core::model::Block::Div(
        folio_core::model::Attr::empty(),
        vec![folio_core::model::Block::Div(
            folio_core::model::Attr::empty(),
            vec![nested_content],
        )],
    ));
    let mut failures = Vec::new();
    let mut outcomes = Vec::new();
    for name in registry.names(Direction::Output) {
        if name == "pdf" {
            outcomes.push("writer pdf: skipped (external renderer route)".to_owned());
            continue;
        }
        let writer = registry.writer(name).expect("listed writer is registered");
        let mut context = scratch.context();
        let mut output = BufferedOutput::default();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            writer.write(
                &document,
                &FormatOptions::default(),
                &mut context,
                &mut output,
            )
        }));
        match result {
            Ok(Ok(())) => outcomes.push(format!("writer {name}: completed")),
            Ok(Err(error)) => outcomes.push(format!("writer {name}: returned {error}")),
            Err(_) => failures.push(format!("writer {name}: panicked")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    eprintln!("writer safety outcomes:\n{}", outcomes.join("\n"));
}
