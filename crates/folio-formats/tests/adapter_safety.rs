//! Bounded native-path probes for every registered adapter. These tests do not
//! invoke external renderers (the PDF writer is intentionally excluded).
use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::registry::{BufferedOutput, Direction, FormatOptions, FormatRegistry};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "folioforge-adapter-safety-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create scratch directory");
        Self(path)
    }

    fn context(&self) -> ConversionContext {
        ConversionContext::new(ResourceOptions {
            input_base: self.0.clone(),
            allowed_roots: vec![self.0.clone()],
            search_paths: Vec::new(),
            quotas: ResourceQuotas {
                max_resource_bytes: 64 * 1024,
                max_total_bytes: 128 * 1024,
                max_resources: 16,
                max_nodes: 4096,
                max_depth: 64,
                max_elapsed: Duration::from_secs(2),
            },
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
fn registered_readers_handle_bounded_malformed_and_generated_inputs() {
    let registry = FormatRegistry::builtins();
    let scratch = Scratch::new();
    let mut generated_lists = Vec::new();
    for depth in [1, 2, 4, 8, 16, 32, 64] {
        let mut input = Vec::with_capacity(depth * 4);
        for level in 0..depth {
            input.extend(std::iter::repeat_n(b' ', level * 2));
            input.extend_from_slice(b"- item\n");
        }
        generated_lists.push(input);
    }
    let mut cases: Vec<&[u8]> = vec![
        b"",
        b"\0\xff malformed",
        b"{ definitely not json",
        b"<root><broken></root>",
        b"\\begin{document}\n\\input{/etc/passwd}\n",
        b"![oversize](data:application/octet-stream;base64,",
        b"[x](../../outside)\n\n\t\t\tdeep",
        b"[unterminated](https://example.invalid/\n\n<not-xml>",
    ];
    cases.extend(generated_lists.iter().map(Vec::as_slice));
    let mut outcomes = Vec::new();
    for name in registry.names(Direction::Input) {
        let reader = registry.reader(name).expect("listed reader is registered");
        let mut completed = 0;
        for &input in &cases {
            // Each invocation gets fresh quotas and state; adapters may accept or
            // reject arbitrary bytes, but must return rather than panic.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                reader.read(input, &FormatOptions::default(), &mut scratch.context())
            }));
            if result.is_err() {
                outcomes.push(format!("reader {name}: panicked on {:?}", input));
                break;
            }
            completed += 1;
        }
        if completed == cases.len() {
            outcomes.push(format!(
                "reader {name}: completed {completed} bounded inputs"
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

/// Exercise every native writer through its buffered sink. PDF is excluded:
/// that route is explicitly an external-engine interface and belongs to the
/// separate renderer validation workflow.
#[test]
fn registered_native_writers_return_structured_results_without_filesystem_sinks() {
    let registry = FormatRegistry::builtins();
    let scratch = Scratch::new();
    let document = folio_core::model::Document::empty();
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
