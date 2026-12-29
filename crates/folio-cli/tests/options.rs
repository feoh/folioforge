//! Options that apply to every format. Expected results were observed with Pandoc 3.14.

mod common;

use common::{isolated_command, temp_path};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

/// A directory of files that commands run in.
struct Workspace(PathBuf);

impl Workspace {
    fn new(label: &str, files: &[(&str, &str)]) -> Self {
        let root = temp_path(label);
        fs::create_dir_all(&root).unwrap();
        for (name, content) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        Self(root)
    }

    fn run(&self, args: &[&str]) -> Output {
        isolated_command(&self.0)
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }

    fn text(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn files_below(directory: &Path) -> usize {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| if path.is_dir() { files_below(&path) } else { 1 })
        .sum()
}

#[test]
fn several_inputs_form_one_text() {
    let files = Workspace::new(
        "inputs",
        &[
            ("a.md", "[x] y"),
            ("b.md", "z\n\n[x]: /u\n"),
            ("c.html", "<b>q</b>"),
        ],
    );
    assert_eq!(
        files.text(&["a.md", "b.md"]),
        "<p><a href=\"/u\">x</a> y</p>\n<p>z</p>\n"
    );
    assert_eq!(files.text(&["c.html", "a.md", "-t", "plain"]), "q [x] y\n");
    assert_eq!(files.run(&["a.md", "none.md"]).status.code(), Some(1));
}

#[test]
fn file_scope_keeps_identifiers_and_references_apart() {
    let files = Workspace::new(
        "scope",
        &[
            ("a.md", "# H\n\n[l](#h) [m](sub/b.md) [n](sub/b.md#h) [x]\n"),
            ("sub/b.md", "# H\n\n[x]: /u\n"),
        ],
    );
    assert_eq!(
        files.text(&["--file-scope", "--wrap=none", "a.md", "sub/b.md"]),
        "<h1 id=\"a.md__h\">H</h1>\n\
         <p><a href=\"#a.md__h\">l</a> <a href=\"#sub__b.md\">m</a> <a href=\"#sub__b.md__h\">n</a> [x]</p>\n\
         <h1 id=\"sub__b.md__h\">H</h1>\n"
    );
    assert!(files.text(&["--file-scope", "a.md"]).contains("id=\"h\""));
}

#[test]
fn images_leave_packages_and_come_back_as_data() {
    let files = Workspace::new("packages", &[("a.md", "![x](i/p.png)\n")]);
    let png = base64_png();
    fs::create_dir_all(files.path("i")).unwrap();
    fs::write(files.path("i/p.png"), &png).unwrap();
    for format in ["docx", "odt", "fodt", "epub", "pptx"] {
        let package = format!("a.{format}");
        files.text(&["a.md", "-o", &package]);
        let media = format!("media-{format}");
        let page = files.text(&[&package, "-t", "html", "--extract-media", &media]);
        assert!(
            page.contains(&format!("src=\"{media}/")),
            "{format}: {page}"
        );
        assert_eq!(files_below(&files.path(&media)), 1, "{format}");
        let archive = format!("{format}.zip");
        let page = files.text(&[&package, "-t", "html", "--extract-media", &archive]);
        assert!(page.contains("src=\"./"), "{format}: {page}");
        assert!(files.path(&archive).is_file());
        let page = files.text(&[&package, "-t", "html", "--embed-resources"]);
        assert!(
            page.contains("data:image/png;base64,iVBOR"),
            "{format}: {page}"
        );
    }
}

fn base64_png() -> Vec<u8> {
    const PIXEL: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0,
        0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89,
    ];
    PIXEL.to_vec()
}

/// Pandoc 3.14 itself does not finish on this input.
#[test]
fn a_stylesheet_that_imports_itself_ends_with_a_warning() {
    let files = Workspace::new(
        "cycle",
        &[
            ("a.html", "<link rel=\"stylesheet\" href=\"a.css\">"),
            ("a.css", "@import url(b.css); a{}"),
            ("b.css", "@import url(a.css); b{}"),
        ],
    );
    let output = files.run(&["-f", "html+raw_html", "--embed-resources", "a.html"]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "<style type=\"text/css\">@import url(a.css); b{} a{}</style>\n"
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("refers to itself"));
}

#[test]
fn warnings_can_be_silenced_logged_or_fatal() {
    let files = Workspace::new("warnings", &[("a.md", "![x](none.png)\n")]);
    let args = ["a.md", "-t", "rtf", "-o", "out.rtf"];
    let run = |extra: &[&str]| files.run(&[&args[..], extra].concat());
    assert!(!run(&["--log=log.json"]).stderr.is_empty());
    assert!(
        fs::read_to_string(files.path("log.json"))
            .unwrap()
            .contains("none.png")
    );
    assert!(run(&["--quiet"]).stderr.is_empty());
    fs::remove_file(files.path("out.rtf")).unwrap();
    assert_eq!(
        run(&["--quiet", "--fail-if-warnings"]).status.code(),
        Some(3)
    );
    assert!(!files.path("out.rtf").exists());
}

#[test]
fn line_endings_follow_the_option() {
    let files = Workspace::new("eol", &[("a.md", "# A\n\nb\n")]);
    assert_eq!(
        files.text(&["a.md", "-t", "markdown", "--eol=crlf"]),
        "# A\r\n\r\nb\r\n"
    );
}

#[test]
fn formats_and_options_fail_with_their_own_statuses() {
    let files = Workspace::new("statuses", &[("a.md", "a\n")]);
    for (args, status) in [
        (&["-f", "nonesuch"][..], 21),
        (&["-t", "nonesuch"], 22),
        (&["-t", "html+nonesuch"], 23),
        (&["--nonesuch"], 6),
        (&["-L", "a.lua"], 83),
        (&["-t", "a.lua"], 84),
        (&["--metadata-file=none.yaml"], 98),
        (&["-t", "docx", "--reference-doc=none.docx"], 99),
    ] {
        let output = files.run(&[&["a.md"], args].concat());
        assert_eq!(output.status.code(), Some(status), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
    }
    // It is not even opened when the output has no use for it.
    files.text(&["a.md", "-t", "html", "--reference-doc=none.docx"]);
}

#[test]
fn page_options_work_in_defaults_files_and_repeated_variables_are_lists() {
    let workspace = Workspace::new(
        "page-defaults",
        &[
            ("a.md", "# Quay\n\n\"low\" <me@x.org>[^1]\n\n[^1]: note\n"),
            (
                "page.html",
                "$for(css)$<$css$>$endfor$$for(x)$[$x$]$endfor$$for(sourcefile)$($sourcefile$)$endfor$\n$title-prefix$ $header-includes$$include-before$$include-after$$body$\n",
            ),
            ("head.html", "HEAD\n"),
            ("before.html", "BEFORE\n"),
            ("after.html", "AFTER\n"),
            (
                "page.yaml",
                "template: page.html\nstandalone: true\ncss: [a.css, b.css]\nidentifier-prefix: q-\nhtml-q-tags: true\nemail-obfuscation: references\ntitle-prefix: Pre\ninclude-in-header: head.html\ninclude-before-body: [before.html]\ninclude-after-body: after.html\nvariables:\n  x: [one, two]\n",
            ),
        ],
    );
    let output = workspace.text(&["a.md", "a.md", "-d", "page.yaml", "-Vx=three"]);
    assert!(output.starts_with(
        "<a.css><b.css>[one][two][three](a.md)(a.md)\nPre HEADBEFOREAFTER<h1 id=\"q-quay\">Quay</h1>\n<p><q>low</q> <a\n"
    ), "{output}");
    for expected in [
        "href=\"&#x6d;&#x61;",
        "id=\"q-footnotes\"",
        "href=\"#q-fnref1\"",
    ] {
        assert!(output.contains(expected), "{expected}: {output}");
    }
    for unknown in ["id-prefix", "log"] {
        fs::write(workspace.path("wrong.yaml"), format!("{unknown}: x\n")).unwrap();
        let refused = workspace.run(&["a.md", "-d", "wrong.yaml"]);
        assert_eq!(refused.status.code(), Some(64), "{unknown}");
    }
}

#[test]
fn wrong_values_give_the_exit_status_of_the_reference() {
    let home = temp_path("statuses");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("in.md"), "text\n").unwrap();
    let run = |arguments: &[&str]| {
        let output = isolated_command(&home)
            .current_dir(&home)
            .args(arguments)
            .arg("in.md")
            .output()
            .unwrap();
        output.status.code()
    };
    for (name, template) in [
        ("no-partial.html", "${gone()}$body$"),
        ("unclosed.html", "$if(title)$ $body$"),
        ("mistake", "$if(title)$ $body$"),
        ("unknown-pipe.html", "$title/shout$"),
        ("whole.html", "$body$"),
    ] {
        fs::write(home.join(name), template).unwrap();
    }
    for (defaults, status) in [
        ("highlight-style: zz", 6),
        ("highlight-style: [zz]", 64),
        ("syntax-highlighting: zz", 6),
        ("columns: zz", 64),
        ("columns: -1", 0),
        ("toc-depth: 0", 0),
        ("slide-level: -1", 0),
        ("metadata: zz", 0),
        ("markdown-headings: zz", 0),
        ("input-files: in.md", 64),
        ("request-headers: [a, b]", 64),
        ("html-math-method: {method: mathjax, url: 3}", 64),
        ("include-in-header: zz", 99),
        ("template: zz", 97),
        ("template: https://localhost/default.html5", 61),
        ("syntax-definition: in.md", 67),
        ("from: ''", 20),
    ] {
        fs::write(home.join("d.yaml"), format!("{defaults}\n")).unwrap();
        assert_eq!(run(&["-d", "d.yaml"]), Some(status), "{defaults}");
    }
    for (arguments, status) in [
        (["-H", "zz"], 99),
        (["--template", "zz"], 97),
        (["--template", "no-partial.html"], 97),
        (["--template", "unclosed.html"], 5),
        (["--template", "unknown-pipe.html"], 5),
        (["--template", "HTTPS://localhost/default.html5"], 61),
        (["--template", "file:whole.html"], 0),
        (["--template", "mistake"], 97),
        (["--syntax-definition", "in.md"], 67),
        (["-t", ""], 20),
        (["--columns", "0"], 6),
    ] {
        assert_eq!(run(&arguments), Some(status), "{arguments:?}");
    }
    // A PDF document uses the template of the format that its engine reads.
    let templates = home.join("data").join("templates");
    fs::create_dir_all(&templates).unwrap();
    for (engine, format) in [("pdflatex", "latex"), ("typst", "typst"), ("groff", "ms")] {
        let engine = format!("--pdf-engine={engine}");
        let arguments = ["--data-dir=data", &engine, "-o", "out.pdf"];
        let missing = [&arguments[..], &["--template=zz"]].concat();
        assert_eq!(run(&missing), Some(97), "{engine}");
        fs::write(templates.join(format!("default.{format}")), "$if(").unwrap();
        assert_eq!(run(&arguments), Some(5), "{engine}");
    }
    fs::remove_dir_all(home).unwrap();
}

#[cfg(unix)]
#[test]
fn templates_come_from_the_data_directory_of_the_user() {
    let home = temp_path("user-data");
    let run = |arguments: &[&str]| {
        let mut command = isolated_command(&home);
        let output = command
            .env_remove("XDG_DATA_HOME")
            .env("HOME", &home)
            .current_dir(&home)
            .args(arguments)
            .arg("in.md")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let install = |directory: &str| {
        let templates = home.join(directory).join("templates");
        fs::create_dir_all(&templates).unwrap();
        fs::write(templates.join("default.html5"), format!("{directory}\n")).unwrap();
    };
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("in.md"), "text\n").unwrap();
    assert!(run(&["-s", "-t", "html"]).starts_with("<!DOCTYPE html>"));
    install(".pandoc");
    assert_eq!(run(&["-s", "-t", "html"]), ".pandoc\n");
    install(".local/share/pandoc");
    assert_eq!(run(&["-s", "-t", "html"]), ".local/share/pandoc\n");
    install("own");
    assert_eq!(run(&["-s", "-t", "html", "--data-dir=own"]), "own\n");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn table_columns_are_measured_against_the_line_width() {
    let home = temp_path("line-width");
    fs::create_dir_all(&home).unwrap();
    let table = "+---+-----+\n| a | b   |\n+---+-----+\n";
    for name in ["in.md", "in.rst"] {
        fs::write(home.join(name), table).unwrap();
        for (columns, width) in [("20", "50%"), ("50", "20%")] {
            let output = isolated_command(&home)
                .current_dir(&home)
                .args(["-t", "html", "--columns", columns, name])
                .output()
                .unwrap();
            let html = String::from_utf8(output.stdout).unwrap();
            assert!(
                html.contains(&format!("style=\"width:{width};\"")),
                "{html}"
            );
        }
    }
    fs::remove_dir_all(home).unwrap();
}
