//! Small inputs that use one definition so often that its copies would take
//! gigabytes, and notes that multiply by using each other.
use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::registry::{FormatOptions, FormatRegistry};
use std::{env, fs, path::Path, process, thread};

const LIMIT: &str = "definitions that are used many times take more memory than the limit allows";

fn read(format: &str, source: &str, base: &Path) -> Result<usize, String> {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: base.to_owned(),
        allowed_roots: vec![base.to_owned()],
        search_paths: Vec::new(),
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap();
    FormatRegistry::builtins()
        .reader(format)
        .unwrap()
        .read(source.as_bytes(), &FormatOptions::default(), &mut context)
        .map(|document| document.blocks.len())
        .map_err(|error| error.message)
}

/// Run with the stack that the command line gives a conversion.
fn with_stack(test: impl FnOnce() + Send + 'static) {
    thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn copies_of_one_definition_stop_at_the_limit() {
    let words = "a ".repeat(50_000);
    let url = format!("http://{}", "u".repeat(200_000));
    let uses = |text: &str| text.repeat(20_000);
    let mut sources = vec![
        ("org", format!("{}\n\n[fn:1] {words}\n", uses("x[fn:1] "))),
        ("djot", format!("{}\n\n[^1]: {words}\n", uses("x[^1] "))),
        ("rst", format!(".. [1] {words}\n\n{}", uses("x [1]_ "))),
        (
            "rst",
            format!(".. |a| replace:: {words}\n\n{}", uses("|a| ")),
        ),
        ("rst", format!(".. _a: {url}\n\n{}", uses("a_ "))),
        ("asciidoc", format!(":a: {words}\n\n{}", uses("{a} "))),
        (
            "man",
            format!(".TH A 1\n.ds a {words}\n{}", uses("\\*[a]\n")),
        ),
        (
            "muse",
            format!("{}\n\nFootnotes:\n[1] {words}\n", uses("x [1] ")),
        ),
        (
            "markdown",
            format!(
                "---\na: &a \"{words}\"\n{}---\n",
                (0..20_000)
                    .map(|i| format!("b{i}: *a\n"))
                    .collect::<String>()
            ),
        ),
    ];
    for format in ["markdown", "gfm", "commonmark_x"] {
        sources.push((format, format!("[^1]: {words}\n\n{}", uses("x[^1] "))));
        sources.push((format, format!("[a]: {url}\n\n{}", uses("[a] "))));
    }
    with_stack(move || {
        let base = env::temp_dir();
        for (format, source) in &sources {
            // The limit is counted anew for the next document on this thread.
            assert_eq!(read(format, source, &base), Err(LIMIT.into()), "{format}");
            assert_eq!(read(format, "a", &base), Ok(1), "{format}");
        }
    });
}

#[test]
fn notes_that_use_each_other_stop_at_the_limit() {
    let notes = |mark: &str, separator: &str| {
        let mut text = format!("x[{mark}1]\n\n");
        for number in 1..12 {
            let next = format!("a[{mark}{}] ", number + 1).repeat(10);
            text.push_str(&format!("[{mark}{number}]{separator} {next}\n\n"));
        }
        text + &format!("[{mark}12]{separator} z\n")
    };
    let sources = [("muse", notes("", "")), ("djot", notes("^", ":"))];
    with_stack(move || {
        for (format, source) in sources {
            assert!(source.len() < 1000);
            assert_eq!(read(format, &source, &env::temp_dir()), Err(LIMIT.into()));
        }
    });
}

#[test]
fn a_file_that_is_included_many_times_stops_at_the_limit() {
    let base = env::temp_dir().join(format!("folioforge-repeated-{}", process::id()));
    fs::create_dir_all(&base).unwrap();
    fs::write(base.join("a.txt"), "a ".repeat(400_000)).unwrap();
    let directory = base.clone();
    with_stack(move || {
        for (format, include) in [
            ("rst", ".. include:: a.txt\n\n"),
            ("latex", "\\input{a.txt}\n\n"),
            ("asciidoc", "include::a.txt[]\n\n"),
        ] {
            assert_eq!(read(format, include, &directory), Ok(1), "{format}");
            assert_eq!(
                read(format, &include.repeat(60), &directory),
                Err(LIMIT.into()),
                "{format}"
            );
        }
    });
    fs::remove_dir_all(base).unwrap();
}
