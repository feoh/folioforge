//! TikiWiki reader probes pinned to Pandoc 3.14 `-f tikiwiki -t json` output.
//! Fixture provenance is recorded in `compat/tiki/reader/README.md`.
use folio_formats::registry::{Direction, ExtensionOverride, FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use serde_json::Value;

fn read_with(source: &str, extensions: &[(&str, bool)]) -> Result<Value, String> {
    let options = FormatOptions {
        extensions: extensions
            .iter()
            .map(|(name, enabled)| ExtensionOverride {
                name: (*name).to_owned(),
                enabled: *enabled,
            })
            .collect(),
        ..FormatOptions::default()
    };
    read_with_format_options(source, options)
}

fn read_with_format_options(source: &str, options: FormatOptions) -> Result<Value, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry
        .reader("tikiwiki")
        .map_err(|error| error.to_string())?;
    registry
        .validate_options(Direction::Input, "tikiwiki", &options)
        .map_err(|error| error.to_string())?;
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas::default(),
        source: None,
    })
    .map_err(|error| error.to_string())?;
    let document = reader
        .read(source.as_bytes(), &options, &mut context)
        .map_err(|error| error.to_string())?;
    serde_json::from_slice(&folio_formats::json::encode(&document).unwrap())
        .map_err(|error| error.to_string())
}

fn read(source: &str) -> Result<Value, String> {
    read_with(source, &[])
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("compat/tiki/reader/", $name, ".tiki")),
            include_str!(concat!("compat/tiki/reader/", $name, ".expected.json")),
        )
    };
}

#[test]
fn tikiwiki_fixtures_match_pandoc_314_snapshots() {
    for (name, source, expected) in [
        fixture!("empty"),
        fixture!("minimal"),
        fixture!("headings"),
        fixture!("wiki-links"),
        fixture!("mediawiki-pair"),
        fixture!("dokuwiki-pair"),
        fixture!("numbered-lists"),
        fixture!("table-delimiters"),
        fixture!("nested-document"),
        fixture!("truncated"),
        fixture!("extensions"),
        fixture!("ordinary"),
    ] {
        assert_eq!(
            read(source).unwrap(),
            json(expected),
            "{name}.tiki differs from Pandoc 3.14"
        );
    }
}

#[test]
fn tikiwiki_identifier_and_line_break_extensions_match_pandoc_314() {
    let source = include_str!("compat/tiki/reader/extensions.tiki");
    for (extension, enabled, expected) in [
        (
            "auto_identifiers",
            false,
            include_str!("compat/tiki/reader/extensions.no_auto_identifiers.expected.json"),
        ),
        (
            "ascii_identifiers",
            true,
            include_str!("compat/tiki/reader/extensions.ascii_identifiers.expected.json"),
        ),
        (
            "gfm_auto_identifiers",
            true,
            include_str!("compat/tiki/reader/extensions.gfm_auto_identifiers.expected.json"),
        ),
        (
            "east_asian_line_breaks",
            true,
            include_str!("compat/tiki/reader/extensions.east_asian_line_breaks.expected.json"),
        ),
    ] {
        assert_eq!(
            read_with(source, &[(extension, enabled)]).unwrap(),
            json(expected),
            "{extension}={enabled} differs from Pandoc 3.14"
        );
    }
    let error = read_with("text\n", &[("raw_html", true)]).unwrap_err();
    assert!(error.contains("raw_html"), "{error}");
}

#[test]
fn out_of_range_character_escape_is_an_error_not_a_panic() {
    let source = include_str!("compat/tiki/reader/invalid-escape.tiki");
    let error = read(source).unwrap_err();
    assert!(error.contains("bad argument: 1114112"), "{error}");
    // Haskell's `read :: Int` wraps, so 2^64 + 65 is the letter A.
    assert_eq!(
        read("~18446744073709551681~ ~55296~\n").unwrap()["blocks"][0]["c"],
        json(r#"[{"t":"Str","c":"A"},{"t":"Space"},{"t":"Str","c":"�"}]"#)
    );
}

#[test]
fn heading_with_trailing_space_continues_onto_next_line() {
    assert_eq!(
        read("! A trailing space \ncontinues the heading\n").unwrap()["blocks"],
        json(
            r#"[{"t":"Header","c":[1,["a-trailing-space-continues-the-heading",[],[]],[{"t":"Str","c":"A"},{"t":"Space"},{"t":"Str","c":"trailing"},{"t":"Space"},{"t":"Str","c":"space"},{"t":"Space"},{"t":"Str","c":"continues"},{"t":"Space"},{"t":"Str","c":"the"},{"t":"Space"},{"t":"Str","c":"heading"}]]}]"#
        )
    );
}

#[test]
fn input_normalization_drops_bom_and_carriage_returns_and_expands_tabs() {
    assert_eq!(
        read("\u{feff}a\r\nb\rc\n\n{CODE()}\tx{CODE}\n-+a\tb+-\n").unwrap()["blocks"],
        json(
            r#"[{"t":"Para","c":[{"t":"Str","c":"a"},{"t":"Space"},{"t":"Str","c":"bc"}]},{"t":"CodeBlock","c":[["",[],[]],"    x"]},{"t":"Para","c":[{"t":"Code","c":[["",[],[]],"a b"]}]}]"#
        )
    );
}

#[test]
fn typed_tab_options_match_pandoc_and_bound_expansion() {
    let source = "{CODE()}\na\tb\n{CODE}\n";
    for (tab_stop, expected) in [(2, "\na b\n"), (8, "\na       b\n")] {
        let actual = read_with_format_options(
            source,
            FormatOptions {
                tab_stop: Some(tab_stop),
                ..FormatOptions::default()
            },
        )
        .unwrap();
        assert_eq!(actual["blocks"][0]["c"][1], expected);
    }
    let preserved = read_with_format_options(
        source,
        FormatOptions {
            preserve_tabs: true,
            ..FormatOptions::default()
        },
    )
    .unwrap();
    assert_eq!(preserved["blocks"][0]["c"][1], "\na\tb\n");

    for tab_stop in [0, usize::MAX] {
        let error = read_with_format_options(
            "\t",
            FormatOptions {
                tab_stop: Some(tab_stop),
                ..FormatOptions::default()
            },
        )
        .unwrap_err();
        assert!(error.contains(if tab_stop == 0 {
            "greater than zero"
        } else {
            "128 MiB reader limit"
        }));
    }
}

#[test]
fn adjacent_inline_results_meld_like_pandoc_builders() {
    assert_eq!(
        read("''a''''b'' __a____b__ a %%% b ~np~~/np~\n").unwrap()["blocks"],
        json(
            r#"[{"t":"Para","c":[{"t":"Emph","c":[{"t":"Str","c":"a"},{"t":"Str","c":"b"}]},{"t":"Space"},{"t":"Strong","c":[{"t":"Str","c":"a"},{"t":"Str","c":"b"}]},{"t":"Space"},{"t":"Str","c":"a"},{"t":"LineBreak"},{"t":"Str","c":"b"},{"t":"Space"},{"t":"Str","c":""}]}]"#
        )
    );
}

#[test]
fn unclosed_openers_backtrack_in_bounded_time_and_depth() {
    // Pandoc backtracks exponentially here; the memoized parser must not,
    // and must stay within a 2 MiB thread stack at its nesting limit.
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let shallow = read(&"''a ".repeat(390)).unwrap();
            let inlines = shallow["blocks"][0]["c"].as_array().unwrap().len();
            let deep = read(&"''a ".repeat(5000));
            let nested = read(&format!(
                "{}x{}\n",
                "__''".repeat(3000),
                "''__".repeat(3000)
            ));
            (inlines, deep, nested)
        })
        .unwrap();
    let (inlines, deep, nested) = handle.join().expect("reader must not overflow the stack");
    assert_eq!(inlines, 390 * 2 - 1);
    assert!(deep.unwrap_err().contains("nested too deeply"));
    assert!(nested.unwrap_err().contains("nested too deeply"));
}

#[test]
fn long_flat_lists_and_continuations_do_not_recurse_per_item() {
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let list = read(&"* item\n".repeat(20_000)).unwrap();
            let continued = read(&format!("* item\n{}", "+ more\n".repeat(20_000))).unwrap();
            (list, continued)
        })
        .unwrap();
    let (list, continued) = handle.join().expect("reader must not overflow the stack");
    assert_eq!(list["blocks"][0]["c"].as_array().unwrap().len(), 20_000);
    assert_eq!(continued["blocks"][0]["c"].as_array().unwrap().len(), 1);
}
