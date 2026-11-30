use folio_formats::registry::{BufferedOutput, Direction, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}
fn render(source: &[u8], standalone: bool) -> Vec<u8> {
    let document = folio_formats::json::decode(source).unwrap();
    let options = FormatOptions {
        standalone,
        ..FormatOptions::default()
    };
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer("t2t")
        .unwrap()
        .write(&document, &options, &mut context(), &mut output)
        .unwrap();
    output.main
}

#[test]
fn t2t_writer_matches_pinned_probe_and_header_behavior() {
    let registry = FormatRegistry::builtins();
    assert!(registry.names(Direction::Output).contains(&"t2t"));
    assert!(!registry.names(Direction::Input).contains(&"t2t"));
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/compat/t2t/writer");
    assert_eq!(
        render(&std::fs::read(dir.join("probe.json")).unwrap(), false),
        std::fs::read(dir.join("probe.t2t")).unwrap()
    );
    assert_eq!(
        render(&std::fs::read(dir.join("probe.json")).unwrap(), true),
        std::fs::read(dir.join("probe-standalone.t2t")).unwrap()
    );
    assert_eq!(
        render(&std::fs::read(dir.join("lossy.json")).unwrap(), false),
        std::fs::read(dir.join("lossy.t2t")).unwrap()
    );
    assert_eq!(
        render(
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[]}"#,
            false
        ),
        b"\n"
    );
    assert_eq!(render(br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"minimal"}]}]}"#, false), b"minimal\n");
}
