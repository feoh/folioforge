use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::org::OrgReader;
use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry, Reader};

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")),
        allowed_roots: vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))],
        search_paths: Vec::new(),
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .expect("resource context")
}

#[test]
fn org_is_registered_as_an_input_adapter() {
    assert!(FormatRegistry::builtins().reader("org").is_ok());
}

#[test]
fn reader_resolves_local_images_through_the_conversion_context() {
    let source = b"See [[file:tests/compat/org/reader/equipment.gif]].";
    let document = OrgReader
        .read(source, &FormatOptions::default(), &mut context())
        .expect("fixture image resolves under the conversion base");
    assert_eq!(document.media_references.len(), 1);
    let reference = &document.media_references[0];
    assert_eq!(
        reference.logical_path,
        "tests/compat/org/reader/equipment.gif"
    );
    let asset = document
        .media
        .get(&reference.digest)
        .expect("media is stored");
    assert_eq!(asset.media_type.as_deref(), Some("image/gif"));
    assert_eq!(
        asset.bytes.as_ref(),
        include_bytes!("compat/org/reader/equipment.gif")
    );
}

#[test]
fn reader_rejects_extensions_it_does_not_implement() {
    let options = FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "citations".to_owned(),
            enabled: true,
        }],
        ..FormatOptions::default()
    };
    let error = OrgReader
        .read(b"A note.", &options, &mut context())
        .expect_err("unimplemented citations extension must not be ignored");
    assert!(
        error
            .message
            .contains("unsupported extension \"citations\"")
    );
}

#[test]
fn recursive_footnotes_terminate_without_recursing_forever() {
    let source = b"See the note[fn:loop].\n\n[fn:loop] Again[fn:loop].\n";
    let document = OrgReader
        .read(source, &FormatOptions::default(), &mut context())
        .expect("recursive references stay bounded");
    assert_eq!(document.blocks.len(), 1);
}

#[test]
fn reader_rejects_inputs_above_the_size_limit() {
    let source = vec![b'x'; 8 * 1024 * 1024 + 1];
    let error = OrgReader
        .read(&source, &FormatOptions::default(), &mut context())
        .expect_err("oversize input must be rejected");
    assert!(error.message.contains("8 MiB limit"));
}
