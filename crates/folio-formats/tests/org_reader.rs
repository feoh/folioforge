use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::org::OrgReader;
use folio_formats::registry::{ExtensionOverride, FormatOptions, FormatRegistry, Reader};

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::current_dir().expect("current directory"),
        allowed_roots: Vec::new(),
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
