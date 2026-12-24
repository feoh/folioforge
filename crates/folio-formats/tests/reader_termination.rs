//! Short inputs that once made a reader run without end, found by fuzzing.
use folio_formats::registry::{FormatOptions, FormatRegistry};
use folio_formats::{ConversionContext, ResourceOptions};
use std::sync::mpsc;
use std::time::Duration;

fn read(format: &'static str, source: String) -> Result<usize, String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            let mut context = ConversionContext::new(ResourceOptions {
                input_base: std::env::temp_dir(),
                allowed_roots: vec![],
                search_paths: vec![],
                quotas: Default::default(),
                source: None,
            })
            .unwrap();
            let result = FormatRegistry::builtins()
                .reader(format)
                .unwrap()
                .read(source.as_bytes(), &FormatOptions::default(), &mut context)
                .map(|document| document.blocks.len())
                .map_err(|error| error.to_string());
            let _ = sender.send(result);
        })
        .unwrap();
    receiver
        .recv_timeout(Duration::from_secs(60))
        .unwrap_or_else(|_| panic!("the {format} reader did not finish"))
}

#[test]
fn unusual_spaces_end_markdown_link_definitions_and_citations() {
    for format in ["markdown", "markdown_mmd", "markdown_strict"] {
        for space in ['\u{a0}', '\u{2028}', '\u{b}', '\u{85}', '\u{3000}'] {
            for source in [
                format!("[]:{space}"),
                format!("[a]: u{space}v\n\n[a]"),
                format!("[@u{space}v]"),
            ] {
                assert!(read(format, source).is_ok());
            }
        }
    }
}

#[test]
fn unclosed_wiki_markup_stops_with_an_error() {
    let vimwiki = "Low water exposes _three_ pools, *tw".repeat(40);
    let error = read("vimwiki", vimwiki).unwrap_err();
    assert!(error.contains("too much backtracking"), "{error}");
    let ordinary = "Low _water_ exposes *three* pools.\n\n".repeat(4000);
    assert!(read("vimwiki", ordinary.clone()).is_ok());
    assert!(read("jira", ordinary).is_ok());
}

#[test]
fn nested_brackets_after_unclosed_delimiters_do_not_double_the_work_per_level() {
    for (format, open) in [
        ("markdown_mmd", "^["),
        ("markdown", "~["),
        ("markdown", "~~["),
    ] {
        let source = format!("{}a{}", open.repeat(60), "]".repeat(60));
        assert!(read(format, source).is_ok(), "{format} {open}");
    }
}

#[test]
fn deeply_nested_djot_inlines_are_an_error() {
    for mark in ["*", "_"] {
        let source = format!("{}a{}", mark.repeat(20_000), mark.repeat(20_000));
        let error = read("djot", source).unwrap_err();
        assert!(error.contains("nesting exceeds 512"), "{error}");
        let shallow = format!("{}a{}", mark.repeat(300), mark.repeat(300));
        assert!(read("djot", shallow).is_ok());
    }
    assert!(read("djot", "*a ".repeat(3000)).is_ok());
}

#[test]
fn nested_muse_lists_and_roff_requests_are_an_error() {
    for (format, open) in [
        ("muse", " 1. a ::"),
        ("muse", " - "),
        ("man", ".de a\n"),
        ("man", ".if n "),
    ] {
        let error = read(format, format!("{}a", open.repeat(30_000))).unwrap_err();
        assert!(error.contains("nested more than 512"), "{format}: {error}");
        assert!(error.len() < 200, "{format}: {error}");
    }
    assert!(read("muse", format!("{}a", " - ".repeat(100))).is_ok());
    assert!(read("man", format!("{}a", ".if n ".repeat(500))).is_ok());
}

#[test]
fn a_line_of_tex_commands_is_read_without_recursion() {
    assert!(read("markdown", "\\a ".repeat(100_000)).is_ok());
}

#[test]
fn creole_errors_name_a_far_column() {
    let error = read("creole", "{{{".repeat(50_000)).unwrap_err();
    assert!(error.contains("column 150001"), "{}", &error[..80]);
    assert!(error.ends_with(&format!("\n{}^", " ".repeat(150_000))));
}

#[test]
fn repeated_typst_content_stops_at_an_output_limit() {
    let source = format!("#let a=[{}]\n{}", "word ".repeat(5000), "#a ".repeat(5000));
    let error = read("typst", source).unwrap_err();
    assert!(error.contains("limit"), "{error}");
}
