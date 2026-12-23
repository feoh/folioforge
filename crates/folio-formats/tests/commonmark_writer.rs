use folio_core::model::Document;
use folio_formats::registry::{BufferedOutput, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};

fn render(name: &str, document: &Document, options: FormatOptions) -> String {
    let registry = FormatRegistry::builtins();
    let writer = registry.writer(name).unwrap();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    writer
        .write(document, &options, &mut context, &mut output)
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

#[test]
fn commonmark_family_registry_registers_both_directions() {
    let registry = FormatRegistry::builtins();
    for name in ["commonmark", "commonmark_x", "gfm"] {
        assert!(registry.writer(name).is_ok());
        assert!(registry.reader(name).is_ok());
    }
}

#[test]
fn ordinary_release_note_exercises_shared_profile_syntax() {
    let document = folio_formats::json::decode(include_bytes!(
        "compat/common/writer/ordinary-release-note.json"
    ))
    .unwrap();
    for name in ["commonmark", "commonmark_x", "gfm"] {
        let output = render(name, &document, FormatOptions::default());
        assert!(output.contains("## Field notes"), "{name}: {output}");
        assert!(
            output.contains("*nested **checklist***"),
            "{name}: {output}"
        );
        assert!(
            output.contains("https://example.test/guide"),
            "{name}: {output}"
        );
        assert!(
            output.contains("A\\|B") || output.contains("A|B"),
            "{name}: {output}"
        );
        assert!(output.contains("<kbd>Ctrl+S</kbd>"), "{name}: {output}");
    }
    for name in ["commonmark_x", "gfm"] {
        let output = render(name, &document, FormatOptions::default());
        assert!(output.contains(r"- \[x\] Ship"), "{name}: {output}");
    }
    let gfm = render("gfm", &document, FormatOptions::default());
    assert!(gfm.contains("https://example.test."), "{gfm}");
}

#[test]
fn commonmark_family_task_lists_can_be_enabled_with_an_extension_override() {
    let document = folio_formats::json::decode(include_bytes!(
        "compat/common/writer/ordinary-release-note.json"
    ))
    .unwrap();
    let enabled_task = render(
        "gfm",
        &document,
        FormatOptions {
            extensions: vec![folio_formats::registry::ExtensionOverride {
                name: "task_lists".into(),
                enabled: true,
            }],
            ..Default::default()
        },
    );
    // Only a ballot box is a task; literal brackets stay escaped text.
    assert!(enabled_task.contains(r"- \[x\] Ship"), "{enabled_task}");
    let boxes = folio_formats::json::decode(
        r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"☒"},{"t":"Space"},{"t":"Str","c":"Ship"}]}]]}]}"#
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(
        render("commonmark_x", &boxes, FormatOptions::default()),
        "- [x] Ship\n"
    );
}

#[test]
fn commonmark_x_extension_only_pipe_table_and_disabled_extension_are_checked() {
    let table = folio_formats::json::decode(include_bytes!(
        "fixtures/pandoc-3.14-markdown-nested-multiline-table.json"
    ))
    .unwrap();
    let output = render("commonmark_x", &table, FormatOptions::default());
    assert!(output.contains("|"), "{output}");
    let disabled = render(
        "commonmark_x",
        &table,
        FormatOptions {
            extensions: vec![folio_formats::registry::ExtensionOverride {
                name: "pipe_tables".into(),
                enabled: false,
            }],
            ..Default::default()
        },
    );
    assert!(!disabled.contains("| ---"), "{disabled}");
}

#[test]
fn commonmark_empty_and_unrepresentable_shapes_are_safe() {
    assert_eq!(
        render("commonmark", &Document::empty(), FormatOptions::default()),
        "\n"
    );
    let lossy = folio_formats::json::decode(include_bytes!(
        "fixtures/pandoc-1.23.1.2-all-constructors.json"
    ))
    .unwrap();
    for name in ["commonmark", "commonmark_x", "gfm"] {
        assert!(render(name, &lossy, FormatOptions::default()).ends_with('\n'));
    }
}
