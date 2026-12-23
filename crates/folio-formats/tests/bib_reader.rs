use folio_core::model::{Document, MetaValue};
use folio_formats::registry::{Direction, ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};

macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("compat/bib/reader/", $name, ".bib")).as_slice(),
            include_bytes!(concat!(
                "compat/bib/reader/",
                $name,
                ".bibtex.expected.json"
            ))
            .as_slice(),
            include_bytes!(concat!(
                "compat/bib/reader/",
                $name,
                ".biblatex.expected.json"
            ))
            .as_slice(),
        )
    };
}

/// A fixture name, its source, and the pinned BibTeX and BibLaTeX outputs.
type Fixture = (&'static str, &'static [u8], &'static [u8], &'static [u8]);

fn fixtures() -> [Fixture; 14] {
    [
        fixture!("two-entries"),
        fixture!("empty"),
        fixture!("minimal"),
        fixture!("syntax"),
        fixture!("names"),
        fixture!("dates"),
        fixture!("case"),
        fixture!("latex"),
        fixture!("commands"),
        fixture!("fields"),
        fixture!("types"),
        fixture!("crossref"),
        fixture!("east-asian"),
        fixture!("ordinary"),
    ]
}

fn expected(json: &[u8]) -> Document {
    folio_formats::json::decode(json).expect("pinned reference JSON decodes")
}

fn read(format: &str, source: &[u8], options: &FormatOptions) -> Result<Document, String> {
    let registry = FormatRegistry::builtins();
    registry
        .validate_options(Direction::Input, format, options)
        .map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    registry
        .reader(format)
        .unwrap()
        .read(source, options, &mut context)
        .map_err(|error| error.to_string())
}

fn references(document: &Document) -> &[MetaValue] {
    match document.metadata.get("references") {
        Some(MetaValue::List(references)) => references,
        other => panic!("references must be a list, got {other:?}"),
    }
}

fn field<'a>(reference: &'a MetaValue, name: &str) -> Option<&'a MetaValue> {
    match reference {
        MetaValue::Map(fields) => fields.get(name),
        other => panic!("a reference must be a map, got {other:?}"),
    }
}

#[test]
fn every_pinned_probe_matches_the_reference_for_both_profiles() {
    for (name, source, bibtex, biblatex) in fixtures() {
        for (format, json) in [("bibtex", bibtex), ("biblatex", biblatex)] {
            let document = read(format, source, &FormatOptions::default()).unwrap();
            assert_eq!(document, expected(json), "{format} {name}");
        }
    }
}

#[test]
fn east_asian_line_breaks_is_accepted_and_changes_nothing() {
    let (_, source, _, _) = fixture!("east-asian");
    let options = FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "east_asian_line_breaks".into(),
            enabled: true,
        }],
        ..FormatOptions::default()
    };
    for (format, json) in [
        (
            "bibtex",
            include_bytes!("compat/bib/reader/east-asian.bibtex-east-asian-on.expected.json")
                .as_slice(),
        ),
        (
            "biblatex",
            include_bytes!("compat/bib/reader/east-asian.biblatex-east-asian-on.expected.json")
                .as_slice(),
        ),
    ] {
        assert_eq!(read(format, source, &options).unwrap(), expected(json));
    }
    let smart = FormatOptions {
        extensions: vec![ExtensionOverride {
            name: "smart".into(),
            enabled: true,
        }],
        ..FormatOptions::default()
    };
    assert!(read("bibtex", source, &smart).is_err());
}

#[test]
fn crossref_inheritance_differs_by_profile() {
    let (_, source, _, _) = fixture!("two-entries");
    let bibtex = read("bibtex", source, &FormatOptions::default()).unwrap();
    let biblatex = read("biblatex", source, &FormatOptions::default()).unwrap();
    for document in [&bibtex, &biblatex] {
        let ids: Vec<_> = references(document)
            .iter()
            .map(|reference| field(reference, "id").cloned())
            .collect();
        assert_eq!(
            ids,
            [
                Some(MetaValue::String("vandermeer2019".into())),
                Some(MetaValue::String("limnology2019".into()))
            ]
        );
        let paper = &references(document)[0];
        assert_eq!(
            field(paper, "issued"),
            Some(&MetaValue::String("2019-06-03/2019-06-07".into()))
        );
        assert!(field(paper, "editor").is_some(), "editor is inherited");
    }
    assert!(field(&references(&bibtex)[0], "container-title").is_none());
    assert!(field(&references(&biblatex)[0], "container-title").is_some());
}

#[test]
fn syntax_errors_report_the_reference_position() {
    for format in ["bibtex", "biblatex"] {
        let error = read(
            format,
            include_bytes!("compat/bib/reader/malformed.bib"),
            &FormatOptions::default(),
        )
        .unwrap_err();
        assert!(
            error.contains("(line 3, column 18):\nunexpected 't'"),
            "{error}"
        );
        let error = read(
            format,
            include_bytes!("compat/bib/reader/truncated.bib"),
            &FormatOptions::default(),
        )
        .unwrap_err();
        assert!(
            error.contains("(line 5, column 1):\nunexpected end of input"),
            "{error}"
        );
    }
}

#[test]
fn every_prefix_of_every_fixture_reads_or_fails_without_panicking() {
    for (_, source, _, _) in fixtures() {
        let text = std::str::from_utf8(source).unwrap();
        for (index, _) in text.char_indices() {
            for format in ["bibtex", "biblatex"] {
                let _ = read(format, &text.as_bytes()[..index], &FormatOptions::default());
            }
        }
    }
}

#[test]
fn deeply_nested_values_do_not_exhaust_the_stack() {
    let depth = 100_000;
    let source = format!(
        "@misc{{deep, title = {{{}{}}}, note = {{{}x}}}}\n",
        "{".repeat(depth),
        "}".repeat(depth),
        "\\'".repeat(depth)
    );
    let document = read("bibtex", source.as_bytes(), &FormatOptions::default()).unwrap();
    assert_eq!(references(&document).len(), 1);
}
