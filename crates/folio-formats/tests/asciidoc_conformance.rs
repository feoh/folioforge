use folio_formats::registry::FormatRegistry;

const MODERN: &str = include_str!("compat/asciidoc/writer/asciidoc.expected");
const LEGACY: &str = include_str!("compat/asciidoc/writer/asciidoc_legacy.expected");
const ALIAS: &str = include_str!("compat/asciidoc/writer/asciidoctor.expected");

#[test]
fn asciidoc_probe_records_pandoc_314_dialect_difference_for_registered_writers() {
    assert_eq!(MODERN, ALIAS);
    assert_ne!(MODERN, LEGACY);
    assert!(MODERN.contains("code++[++with++]++brackets"));
    assert!(LEGACY.contains("code[with]brackets"));

    let registry = FormatRegistry::builtins();
    for name in ["asciidoc", "asciidoc_legacy", "asciidoctor"] {
        assert!(registry.writer(name).is_ok());
    }
    assert!(registry.reader("asciidoc").is_ok());
    for name in ["asciidoc_legacy", "asciidoctor"] {
        assert!(registry.reader(name).is_err());
    }
}
