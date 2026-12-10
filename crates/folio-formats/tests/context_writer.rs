use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::PathBuf;
fn write(bytes: &[u8], standalone: bool) -> String {
    let document = folio_formats::json::decode(bytes).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    FormatRegistry::builtins()
        .writer("context")
        .unwrap()
        .write(
            &document,
            &FormatOptions {
                standalone,
                ..Default::default()
            },
            &mut context,
            &mut output,
        )
        .unwrap();
    String::from_utf8(output.main).unwrap()
}
#[test]
fn context_writer_renders_structures_and_drops_unknown_raw_content() {
    let output = write(include_bytes!("compat/context/writer/probe.json"), false);
    assert!(
        output.contains(
            "\\startsectionlevel[title={Heading \\# 50\\letterpercent{}},reference={sec}]"
        )
    );
    assert!(output.contains(
        "\\startsectionlevel[title={Explicit unnumbered},reference={unnum},number=no,incrementnumber=no]"
    ));
    assert!(output.contains("\\goto{reserved URL}[url(https://example.test/a&b?x=1\\#part)]"));
    assert!(output.contains("\\stopsectionlevel"));
    assert!(output.contains("\\startenumerate"));
    assert!(output.contains("\\startxtable"));
    assert!(output.contains("\\starttyping\n<literal> & code\n\\stoptyping"));
    assert!(output.contains("\\startformula x^2 + y^2 \\stopformula"));
    assert!(!output.contains("unsupported"));
}
#[test]
fn context_writer_supports_empty_minimal_and_standalone_template() {
    assert_eq!(
        write(include_bytes!("compat/context/writer/empty.json"), false),
        "\n"
    );
    assert_eq!(
        write(include_bytes!("compat/context/writer/minimal.json"), false),
        "Minimal text\n"
    );
    assert!(
        write(include_bytes!("compat/context/writer/minimal.json"), true)
            .starts_with("\\setupinteraction[state=start]\n\\setuppagenumbering[location={footer,middle}]\n\\defineitemgroup[enumerate]\n")
    );
}
