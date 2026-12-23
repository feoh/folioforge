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
    for name in ["grouping", "types", "names", "people"] {
        let source = format!("{name}.md");
        assert_matches(
            &["-t", "html", "--wrap=none", "-C", &source],
            &format!("{name}.chicago.html"),
        );
    }
}

#[test]
fn note_styles_place_footnotes_after_punctuation() {
    for name in ["notes", "names"] {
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
