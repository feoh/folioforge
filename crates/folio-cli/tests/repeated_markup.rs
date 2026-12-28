//! Markup that is opened over and over and never closed must not take time
//! that grows with the square of its length.

mod common;

use common::{isolated_command, temp_path};
use std::fs;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

const REPEATS: usize = 5_000;
/// Far more than any of these needs, and far less than the quadratic readers
/// took.
const LIMIT: Duration = Duration::from_secs(60);

#[test]
fn unclosed_markup_is_read_in_reasonable_time() {
    let home = temp_path("repeated");
    fs::create_dir_all(&home).unwrap();
    let few = [
        ("creole", "|a|\n"),
        ("dokuwiki", "'a "),
        ("dokuwiki", "= a\n"),
        ("man", "a\n"),
        ("markdown", "'a "),
        ("markdown", "[a]("),
        ("markdown_strict", "<pre>"),
        ("mediawiki", "[[a "),
        ("mediawiki", "{{{a\n"),
        ("muse", "* a\n"),
        ("muse", "<div>\n"),
        ("rst", "{{a|"),
        ("twiki", "=a "),
        ("twiki", "{{a|"),
        ("vimwiki", "{{a|"),
        ("vimwiki", "%{a}"),
    ]
    .map(|(format, mark)| (format, mark, REPEATS));
    // These have to be long before the time shows.
    let many = [
        ("asciidoc", "["),
        ("asciidoc", "[a "),
        ("asciidoc", "<<"),
        ("asciidoc", "[fn:: "),
        ("haddock", "+-+\n"),
        ("markdown", "[^a]: b\n"),
        ("textile", "&#"),
        ("twiki", "<!-- "),
        ("twiki", "{|\n|a\n"),
        ("creole", "[["),
        ("creole", "<"),
        ("djot", "[a]("),
        ("dokuwiki", "a+"),
        ("dokuwiki", "a&"),
        ("dokuwiki", "(("),
        ("gfm", "{$"),
        ("jira", "a-"),
        ("markdown", "<a"),
        ("markdown", "\\a{"),
        ("markdown", "$\\text{a "),
        ("mediawiki", "=a=\n"),
        ("rst", "a-"),
        ("rst", ":a"),
        ("textile", "&"),
        ("tikiwiki", ";a\n"),
        ("twiki", "|a\n"),
        ("twiki", "<"),
        ("vimwiki", "|a\n"),
        ("vimwiki", ":a"),
        ("dokuwiki", "[["),
        ("dokuwiki", "<code>"),
        ("dokuwiki", "{{"),
        ("haddock", "<<"),
        ("haddock", "["),
        ("markdown", "`a` "),
        ("markdown", "$a$ "),
        ("markdown", "`"),
        ("markdown", "<!--"),
        ("mediawiki", "<math>"),
        ("mediawiki", "<nowiki>"),
        ("muse", "<<<"),
        ("t2t", "*a*"),
        ("textile", "- a\n"),
        ("tikiwiki", "(("),
        ("twiki", "[["),
        ("vimwiki", "[["),
        ("vimwiki", "- a\n"),
    ]
    .map(|(format, mark)| (format, mark, 150_000 / mark.len()));
    for (format, mark, repeats) in few.into_iter().chain(many) {
        convert(&home, format, "native", mark, &mark.repeat(repeats));
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn long_lines_and_reused_macros_are_read_in_reasonable_time() {
    let home = temp_path("repeated-long");
    fs::create_dir_all(&home).unwrap();
    let row = "<tr><td>a <b>b</b></td><td>c</td></tr>";
    let table = format!("<table>{}</table>\n", row.repeat(15_000));
    convert(&home, "markdown", "native", "an HTML table", &table);
    let macros = "\\newcommand{\\a}[1]{\\mathbf{#1}+\\bar{#1}}\n\
        \\newcommand{\\b}[2]{\\a{#1}\\a{#2}}\n\n";
    let uses = format!(
        "{macros}{}",
        "Text $\\b{a}{b}$ and \\a{x}.\n\n".repeat(20_000)
    );
    convert(&home, "markdown", "native", "macros", &uses);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn runs_of_ampersands_are_written_in_reasonable_time() {
    let home = temp_path("repeated-written");
    fs::create_dir_all(&home).unwrap();
    for mark in ["&", "&a", "&#"] {
        let text = mark.repeat(400_000 / mark.len());
        let json = format!(
            r#"{{"pandoc-api-version":[1,23,1],"meta":{{}},"blocks":[{{"t":"Para","c":[{{"t":"Str","c":"{text}"}}]}}]}}"#
        );
        convert(&home, "json", "markdown", mark, &json);
        assert_eq!(
            fs::read_to_string(home.join("output")).unwrap().trim_end(),
            text
        );
    }
    fs::remove_dir_all(home).unwrap();
}

fn convert(home: &Path, from: &str, to: &str, name: &str, source: &str) {
    let input = home.join("input");
    fs::write(&input, source).unwrap();
    let mut child = isolated_command(home)
        .args(["-f", from, "-t", to, "-o", "output"])
        .arg(&input)
        .current_dir(home)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() > LIMIT {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("{from}: {name:?} takes too long");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{from}: {name:?}");
}
