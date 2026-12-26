use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;
fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}
fn write(bytes: &[u8], standalone: bool) -> String {
    let doc = folio_formats::json::decode(bytes).unwrap();
    let mut ctx = context();
    let mut out = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer("texinfo")
        .unwrap()
        .write(
            &doc,
            &FormatOptions {
                standalone,
                ..Default::default()
            },
            &mut ctx,
            &mut out,
        )
        .unwrap();
    String::from_utf8(out.main).unwrap()
}
#[test]
fn texinfo_zero_width_columns_use_content_samples() {
    let output = write(
        include_bytes!("compat/xml/writer/zero-column-widths.json"),
        false,
    );
    let tables: Vec<_> = output
        .lines()
        .filter(|line| line.starts_with("@multitable"))
        .collect();

    assert_eq!(
        tables,
        [
            "@multitable {a} ",
            "@multitable {a} {a} ",
            "@multitable @columnfractions 0.00 0.50 ",
            "@multitable {a} {a} ",
        ]
    );
}

#[test]
fn texinfo_writer_emits_nodes_menu_links_and_texinfo_escaping() {
    let text = write(
        include_bytes!("compat/texinfo/writer/independent-probe.json"),
        true,
    );
    assert!(text.contains("@node Overview\n@chapter Overview"));
    assert!(text.contains("@node Overview 2\n@chapter Overview"));
    assert!(text.contains("* Overview::"));
    assert!(text.contains("@ref{Details,,the details}"));
    assert!(text.contains("Literal @@@{"));
    assert!(text.contains(
        "@verbatim\nprintf '@{'
@end verbatim"
    ));
    assert!(text.contains("@itemize"));
    assert!(text.contains("@bye\n"));
}
#[test]
fn texinfo_writer_omits_unsupported_raw_blocks_and_handles_empty_document() {
    assert_eq!(
        write(include_bytes!("compat/texinfo/writer/empty.json"), false),
        "@node Top\n@top Top\n"
    );
    assert_eq!(
        write(include_bytes!("compat/texinfo/writer/raw-html.json"), false),
        "@node Top\n@top Top\n\nafter raw\n"
    );
    assert_eq!(
        write(include_bytes!("compat/texinfo/writer/notes.json"), false),
        "@node Top\n@top Top\n\nbefore@footnote{Secret note content.}after\n"
    );
}
