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

const DIALECTS: [(&str, &[u8]); 6] = [
    (
        "bbcode",
        include_bytes!("compat/bbcode/writer/snapshots/bbcode.txt"),
    ),
    (
        "bbcode_fluxbb",
        include_bytes!("compat/bbcode/writer/snapshots/bbcode_fluxbb.txt"),
    ),
    (
        "bbcode_hubzilla",
        include_bytes!("compat/bbcode/writer/snapshots/bbcode_hubzilla.txt"),
    ),
    (
        "bbcode_phpbb",
        include_bytes!("compat/bbcode/writer/snapshots/bbcode_phpbb.txt"),
    ),
    (
        "bbcode_steam",
        include_bytes!("compat/bbcode/writer/snapshots/bbcode_steam.txt"),
    ),
    (
        "bbcode_xenforo",
        include_bytes!("compat/bbcode/writer/snapshots/bbcode_xenforo.txt"),
    ),
];

#[test]
fn bbcode_dialects_match_distinct_pandoc_314_snapshots() {
    let registry = FormatRegistry::builtins();
    for (name, expected) in DIALECTS {
        let document = folio_formats::json::decode(include_bytes!(
            "compat/bbcode/writer/independent-probe.json"
        ))
        .unwrap();
        let mut output = BufferedOutput::default();
        registry
            .writer(name)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        assert_eq!(output.main, expected, "snapshot mismatch for {name}");
    }
    let names = registry.names(Direction::Output);
    for (name, _) in DIALECTS {
        assert!(
            names.contains(&name),
            "missing output registration for {name}"
        );
        assert!(registry.reader(name).is_err(), "{name} is output-only");
    }
}

#[test]
fn bbcode_dialects_render_notes_with_their_reference_dividers() {
    let document =
        folio_formats::json::decode(include_bytes!("compat/bbcode/writer/notes.json")).unwrap();
    let registry = FormatRegistry::builtins();
    for (name, divider) in [
        ("bbcode", "* * *"),
        ("bbcode_fluxbb", "* * *"),
        ("bbcode_hubzilla", "[hr]"),
        ("bbcode_phpbb", "* * *"),
        ("bbcode_steam", "[hr]"),
        ("bbcode_xenforo", "[hr]"),
    ] {
        let mut output = BufferedOutput::default();
        registry
            .writer(name)
            .unwrap()
            .write(
                &document,
                &FormatOptions::default(),
                &mut context(),
                &mut output,
            )
            .unwrap();
        let text = String::from_utf8(output.main).unwrap();
        assert!(text.starts_with("Forum note probe(1).\n\n"), "{name}");
        assert!(
            text.contains(&format!("{divider}\n\n(1) Footnote content.")),
            "{name}"
        );
    }
}

#[test]
fn bbcode_dialects_handle_empty_and_lossy_documents() {
    let registry = FormatRegistry::builtins();
    for (name, _) in DIALECTS {
        let mut conversion = context();
        for (fixture, expected) in [
            ("empty.json", b"\n".as_slice()),
            ("lossy.json", b"following prose\n".as_slice()),
        ] {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/compat/bbcode/writer")
                .join(fixture);
            let document = folio_formats::json::decode(&std::fs::read(path).unwrap()).unwrap();
            let mut output = BufferedOutput::default();
            registry
                .writer(name)
                .unwrap()
                .write(
                    &document,
                    &FormatOptions::default(),
                    &mut conversion,
                    &mut output,
                )
                .unwrap();
            assert_eq!(output.main, expected, "{fixture} for {name}");
        }
    }
}
