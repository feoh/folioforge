//! Citation options. The expected files are the output of Pandoc 3.14; see
//! `fixtures/README.md`.

mod common;

use common::{isolated_command, temp_path};
use std::fs;
use std::path::Path;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/citations");

fn converted(arguments: &[&str]) -> String {
    let home = temp_path("citations-home");
    fs::create_dir_all(&home).unwrap();
    let output = isolated_command(&home)
        .current_dir(FIXTURES)
        .args(["-f", "markdown"])
        .args(arguments)
        .output()
        .unwrap();
    fs::remove_dir_all(&home).unwrap();
    assert!(
        output.status.success(),
        "{arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn assert_matches(arguments: &[&str], expected: &str) {
    let path = Path::new(FIXTURES).join(expected);
    let expected = fs::read_to_string(&path).unwrap();
    for (number, (actual, expected)) in converted(arguments)
        .lines()
        .zip(expected.lines())
        .enumerate()
    {
        assert_eq!(actual, expected, "{} line {}", path.display(), number + 1);
    }
    assert_eq!(converted(arguments), expected, "{}", path.display());
}

#[test]
fn the_default_style_groups_sorts_and_disambiguates() {
    for name in [
        "grouping",
        "types",
        "names",
        "people",
        "given",
        "scripts",
        "order",
        "apart",
        "nested",
        "divisions",
    ] {
        let source = format!("{name}.md");
        assert_matches(
            &["-t", "html", "--wrap=none", "-C", &source],
            &format!("{name}.chicago.html"),
        );
    }
}

#[test]
fn bundled_locales_give_dates_names_and_locators_of_each_language() {
    for language in [
        "de-DE",
        "de-AT",
        "fr-FR",
        "es-ES",
        "pt-PT",
        "pt-BR",
        "ja",
        "zh-CN",
        "zh-TW",
        "ar",
        "ru",
        "sr-Latn-RS",
    ] {
        let source = format!("locales/{language}.md");
        let arguments = ["-t", "plain", "--wrap=none", "-C", &source];
        assert_matches(&arguments, &format!("locales/{language}.chicago.txt"));
        assert_matches(
            &[&arguments[..], &["--csl=locales/terms.csl"]].concat(),
            &format!("locales/{language}.terms.txt"),
        );
    }
}

#[test]
fn missing_terms_and_ordinal_genders_are_handled_as_pandoc_does() {
    for language in [
        "en-US", "de-CH", "it-IT", "nl-NL", "he-IL", "ms-MY", "ru-RU", "fr-FR", "lt-LT",
    ] {
        let source = format!("locales/rules-{language}.md");
        assert_matches(
            &[
                "-t",
                "plain",
                "--wrap=none",
                "-C",
                "--csl=locales/rules.csl",
                &source,
            ],
            &format!("locales/rules-{language}.txt"),
        );
    }
}

#[test]
fn note_styles_place_footnotes_after_punctuation() {
    for name in ["notes", "names", "nested", "apart"] {
        let source = format!("{name}.md");
        let arguments = [
            "-t",
            "html",
            "--wrap=none",
            "-C",
            "--csl=notes.csl",
            &source,
        ];
        assert_matches(&arguments, &format!("{name}.notes.html"));
    }
}

#[test]
fn numeric_styles_collapse_ranges_and_link() {
    for name in ["grouping", "names"] {
        let source = format!("{name}.md");
        let arguments = [
            "-t",
            "html",
            "--wrap=none",
            "--citeproc",
            "--csl=numbers",
            "-M",
            "link-citations",
            "-M",
            "reference-section-title=Works cited",
            &source,
        ];
        assert_matches(&arguments, &format!("{name}.numbers.html"));
    }
}

#[test]
fn given_names_tell_apart_lists_that_are_already_complete() {
    assert_matches(
        &[
            "-t",
            "html",
            "--wrap=none",
            "-C",
            "--csl=full-names.csl",
            "given.md",
        ],
        "given.full-names.html",
    );
}

#[test]
fn year_suffixes_collapse_and_repeated_authors_are_replaced() {
    assert_matches(
        &[
            "-t",
            "html",
            "--wrap=none",
            "-C",
            "--csl=collapse.csl",
            "collapse.md",
        ],
        "collapse.collapse.html",
    );
}

#[test]
fn a_bibliography_division_stays_as_it_is_when_nothing_is_cited() {
    let root = temp_path("citations-none");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("doc.md"), "::: {#refs .own}\nKept\n:::\n").unwrap();
    let output = isolated_command(&root)
        .current_dir(&root)
        .args(["-f", "markdown", "-t", "native", "-C", "doc.md"])
        .output()
        .unwrap();
    let native = String::from_utf8(output.stdout).unwrap();
    let expected = r#"[ Div ( "refs" , [ "own" ] , [] ) [ Para [ Str "Kept" ] ] ]"#;
    assert_eq!(native.trim(), expected);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_style_that_repeats_a_long_text_is_refused() {
    let root = temp_path("citations-repeats");
    fs::create_dir_all(&root).unwrap();
    let long = "x".repeat(100_000);
    let title = format!(r#"[{{"id": "k", "type": "book", "title": "{long}"}}]"#);
    fs::write(root.join("refs.json"), title).unwrap();
    let document = "---\nbibliography: refs.json\ncsl: repeats.csl\n---\n[@k]\n";
    fs::write(root.join("doc.md"), document).unwrap();
    let mut macros = String::new();
    for depth in 0..15 {
        let call = format!(r#"<text macro="m{}"/>"#, depth + 1);
        macros += &format!(r#"<macro name="m{depth}">{call}{call}</macro>"#);
    }
    for leaf in [
        r#"<text variable="title"/>"#.to_owned(),
        format!(r#"<text value="{long}"/>"#),
    ] {
        let style = format!(
            r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0">{macros}<macro name="m15">{leaf}</macro><citation><layout><text macro="m0"/></layout></citation></style>"#
        );
        fs::write(root.join("repeats.csl"), style).unwrap();
        let output = isolated_command(&root)
            .current_dir(&root)
            .args(["-f", "markdown", "-t", "html", "-C", "doc.md"])
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{error}");
        assert!(error.contains("too much work or memory"), "{error}");
        assert!(output.stdout.is_empty());
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn citations_stay_in_the_document_tree() {
    assert_matches(
        &["-t", "native", "-C", "--csl=numbers.csl", "grouping.md"],
        "grouping.numbers.native",
    );
}

#[test]
fn latex_packages_take_citations() {
    for method in ["natbib", "biblatex"] {
        let option = format!("--{method}");
        let expected = format!("latex.{method}.tex");
        assert_matches(&["-t", "latex", &option, "latex.md"], &expected);
    }
}

#[test]
fn option_files_are_recorded_as_metadata() {
    let output = converted(&[
        "-t",
        "json",
        "-s",
        "--bibliography=a.bib",
        "--bibliography=b.json",
        "--csl=x.csl",
        "--citation-abbreviations=y.json",
        "latex.md",
    ]);
    for part in [
        r#""bibliography":{"t":"MetaList","c":[{"t":"MetaString","c":"a.bib"},{"t":"MetaString","c":"b.json"}]}"#,
        r#""csl":{"t":"MetaString","c":"x.csl"}"#,
        r#""citation-abbreviations":{"t":"MetaString","c":"y.json"}"#,
    ] {
        assert!(output.contains(part), "{part}");
    }
}

#[test]
fn citations_work_with_the_options_of_the_output() {
    let cases: [(&[&str], &str); 7] = [
        (
            &["-t", "markdown", "-C", "combined.md"],
            "combined.markdown.md",
        ),
        (
            &["-t", "typst", "-s", "-C", "combined.md"],
            "combined.typst.typ",
        ),
        (&["-t", "org", "-C", "combined.md"], "combined.org.org"),
        (
            &[
                "-t",
                "html",
                "-C",
                "--id-prefix=p-",
                "--reference-location=block",
                "combined.md",
            ],
            "combined.prefix.html",
        ),
        (
            &[
                "-t",
                "latex",
                "-s",
                "--natbib",
                "--bibliography=refs.bib",
                "combined.md",
            ],
            "combined.natbib.tex",
        ),
        (
            &[
                "-t",
                "latex",
                "-s",
                "--biblatex",
                "--bibliography=refs.bib",
                "combined.md",
            ],
            "combined.biblatex.tex",
        ),
        (
            &[
                "-t",
                "beamer",
                "-s",
                "--natbib",
                "--bibliography=refs.bib",
                "combined.md",
            ],
            "combined.natbib.beamer.tex",
        ),
    ];
    for (arguments, expected) in cases {
        assert_matches(arguments, expected);
    }
}

#[test]
fn only_the_command_line_may_name_a_bibliography_elsewhere() {
    let root = temp_path("citations-outside");
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    let entry = "@book{k, title={Elsewhere}, author={Doe, Jane}, year={2001}}\n";
    fs::write(root.join("outside.bib"), entry).unwrap();
    fs::write(work.join("plain.md"), "@k\n").unwrap();
    let document = "---\nbibliography: ../outside.bib\n---\n@k\n";
    fs::write(work.join("names.md"), document).unwrap();
    let run = |arguments: &[&str]| {
        isolated_command(&root)
            .current_dir(&work)
            .args(["-f", "markdown", "-t", "plain", "-C"])
            .args(arguments)
            .output()
            .unwrap()
    };
    for option in [
        "--bibliography=../outside.bib",
        "--metadata=bibliography=../outside.bib",
    ] {
        let output = run(&[option, "plain.md"]);
        assert!(output.status.success(), "{option}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("Elsewhere"));
    }
    let refused = run(&["names.md"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    for option in ["--bibliography=none.bib", "--csl=none.csl"] {
        assert_eq!(
            run(&[option, "plain.md"]).status.code(),
            Some(99),
            "{option}"
        );
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn attributes_of_a_style_may_follow_any_white_space() {
    assert_matches(
        &[
            "-t",
            "plain",
            "-C",
            "--csl=position-tab.csl",
            "position-tab.md",
        ],
        "position-tab.txt",
    );
}

#[test]
fn verbose_names_the_filter_and_its_files_each_time() {
    let directory = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../folio-formats/tests/compat/options"
    );
    let run = |options: &[&str]| {
        let output = isolated_command(&temp_path("verbose-citeproc"))
            .args(["--csl=harbour-short", "citations-in-verbose-run.md"])
            .args(options)
            .current_dir(directory)
            .output()
            .unwrap();
        String::from_utf8(output.stderr).unwrap()
    };
    let messages = run(&["--verbose", "--citeproc", "--citeproc"]);
    let messages: Vec<_> = messages
        .lines()
        .map(|line| line.trim_start_matches("folioforge: "))
        .collect();
    let expected = [
        "info: Running filter citeproc",
        "info: Loaded harbour-short.csl from harbour-short.csl",
        "info: Loaded harbour.bib from harbour.bib",
        "warning: Citeproc: citation reef not found",
        "info: Completed filter citeproc in ",
    ];
    assert!(messages.len() >= 2 * expected.len(), "{messages:?}");
    for pass in messages.chunks(expected.len()).take(2) {
        for (message, start) in pass.iter().zip(expected) {
            assert!(message.starts_with(start), "{message} is not {start}");
        }
    }
    assert_eq!(
        run(&["--citeproc"]),
        "folioforge: warning: Citeproc: citation reef not found\n"
    );
}
