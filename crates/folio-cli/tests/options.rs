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

/// Text of a document in a message cannot give orders to the terminal. The log
/// file keeps it, escaped as JSON.
#[test]
fn messages_show_control_characters_as_symbols() {
    let directory = temp_path("control-characters-in-messages");
    fs::create_dir_all(&directory).unwrap();
    let input = directory.join("a.md");
    fs::write(&input, "$\\text{\u{1b}[31m\u{7}\u{9b}2J}\\foo$\n").unwrap();
    let output = isolated_command(&directory)
        .args(["-f", "markdown", "-t", "html", "--math-method=mathml"])
        .arg(format!("--log={}", directory.join("log").display()))
        .arg(&input)
        .output()
        .unwrap();
    let message = String::from_utf8(output.stderr).unwrap();
    let log = fs::read_to_string(directory.join("log")).unwrap();
    fs::remove_dir_all(&directory).unwrap();
    assert!(
        message.contains("\u{241b}[31m\u{2407}\u{fffd}2J"),
        "{message:?}"
    );
    assert!(
        !message.chars().any(|ch| ch.is_control() && ch != '\n'),
        "{message:?}"
    );
    assert!(log.contains("\\u001b[31m"), "{log}");
}

#[test]
fn the_log_file_has_the_place_of_a_missing_include() {
    let files = Workspace::new(
        "include-places",
        &[
            ("a.tex", "a\n\n\\include{none}\n"),
            ("a.rst", "a\n\n.. include:: none.rst\n\nb\n"),
            ("a.org", "- a\n\n  #+INCLUDE: \"none.org\"\n"),
            ("a.man", ".SH a\n.so none.man\nb\n"),
        ],
    );
    for (format, input, source, line, column) in [
        ("latex", "a.tex", "a.tex", 3, 15),
        ("rst", "a.rst", "a.rst", 5, 1),
        ("org", "a.org", "a.org_chunk", 4, 1),
        ("man", "a.man", "a.man", 3, 1),
    ] {
        let output = files.run(&["-f", format, input, "-t", "plain", "--log=log.json"]);
        let path = input.replace('a', "none").replace("mnonen", "man");
        let text =
            format!("Could not load include file {path} at {source} line {line} column {column}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!("folioforge: warning: {text}\n")
        );
        let log = fs::read_to_string(files.path("log.json")).unwrap();
        let expected = format!(
            r#"[
    {{
        "type": "CouldNotLoadIncludeFile",
        "verbosity": "WARNING",
        "path": "{path}",
        "source": "{source}",
        "line": {line},
        "column": {column},
        "pretty": "{text}"
    }}
]"#
        );
        assert_eq!(log.trim_end(), expected);
    }
}

#[test]
fn ignored_inputs_are_not_read_but_name_the_document() {
    let files = Workspace::new(
        "ignored-inputs",
        &[
            ("a.md", "Not read\n"),
            ("defaults.yaml", "ignore-args: true\ninput-files: [a.md]\n"),
            (
                "names.html",
                "$for(sourcefile)$<$sourcefile$>$endfor$ $pagetitle$ $body$\n",
            ),
        ],
    );
    let shown =
        |args: &[&str]| files.text(&[args, &["-t", "html", "--template=names.html"]].concat());
    assert_eq!(
        shown(&["--ignore-args", "a.md", "none.md"]),
        "<a.md><none.md> a \n"
    );
    assert_eq!(
        shown(&["--defaults=defaults.yaml", "b.md"]),
        "<a.md><b.md> a \n"
    );
    assert_eq!(shown(&["--ignore-args"]), "<-> - \n");
}

#[test]
fn what_a_reader_does_not_understand_is_a_warning() {
    let files = Workspace::new(
        "reader-warnings",
        &[
            ("a.djot", "[x][y]\n"),
            ("a.org", "#+OPTIONS: zz:t\nx\n"),
            (
                "a.fb2",
                "<FictionBook><nosuch/><body><section><p>x</p></section></body></FictionBook>",
            ),
            ("a.rst", ".. raw:: html\n   :file: none.html\n\nx\n"),
            ("b.rst", ".. raw:: html\n   :url: http://a.invalid/\n\nx\n"),
        ],
    );
    for (name, kind, field, value) in [
        ("a.djot", "ReferenceNotFound", "contents", "y"),
        ("a.org", "UnknownOrgExportOption", "option", "zz:t"),
        ("a.fb2", "UnexpectedXmlElement", "element", "nosuch"),
        ("a.rst", "CouldNotLoadIncludeFile", "path", "none.html"),
        (
            "b.rst",
            "CouldNotFetchResource",
            "path",
            "http://a.invalid/",
        ),
    ] {
        let format = name.split_once('.').unwrap().1;
        let run = |extra: &[&str]| {
            let args = [name, "-f", format, "-t", "html", "--log=log.json"];
            files.run(&[&args[..], extra].concat())
        };
        let output = run(&[]);
        assert!(output.status.success(), "{name}");
        assert!(String::from_utf8(output.stdout).unwrap().contains('x'));
        let log = fs::read_to_string(files.path("log.json")).unwrap();
        let log: Vec<serde_json::Value> = serde_json::from_str(&log).unwrap();
        assert_eq!(log.len(), 1, "{name}");
        assert_eq!(
            (&log[0]["type"], &log[0][field]),
            (&kind.into(), &value.into())
        );
        assert_eq!(run(&["--fail-if-warnings"]).status.code(), Some(3));
    }
}

#[test]
fn repeated_attributes_are_warned_of_and_logged() {
    let source = "# [h]{b=1 b=2}\n\n[x]{a=1 a=\"é2\\\\\"} ![i](data:image/png;base64,iVBORw0KGgo=){width=1 width=2}\n";
    let files = Workspace::new("repeated-attributes", &[("a.md", source)]);
    let run = |extra: &[&str]| files.run(&[&["a.md", "--log=log.json"][..], extra].concat());
    let warnings = "folioforge: warning: Ignoring duplicate attribute b=\"2\".\n\
                    folioforge: warning: Ignoring duplicate attribute a=\"\\233\\&2\\\\\".\n";
    let output = run(&["-t", "html"]);
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), warnings);
    let log = fs::read_to_string(files.path("log.json")).unwrap();
    let log: Vec<serde_json::Value> = serde_json::from_str(&log).unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[1]["type"], "DuplicateAttribute");
    assert_eq!(log[1]["attribute"], "a");
    assert_eq!(log[1]["value"], "é2\\");
    for format in ["html4", "revealjs", "epub2", "epub3", "chunkedhtml"] {
        let output = run(&["-t", format, "-o", "out", "--fail-if-warnings"]);
        assert_eq!(output.status.code(), Some(3), "{format}");
    }
    // Other writers keep these attributes or have no use for them.
    for format in ["markdown", "latex"] {
        let output = run(&["-t", format, "--fail-if-warnings"]);
        assert!(output.status.success(), "{format}");
        assert_eq!(output.stderr, b"", "{format}");
    }
}

#[test]
fn what_a_writer_leaves_out_is_shown_on_request_and_always_logged() {
    let files = Workspace::new("notices", &[("a.md", "`x`{=foo}\n")]);
    let args = ["a.md", "-t", "html", "-s", "--log=log.json"];
    let run = |extra: &[&str]| {
        let output = files.run(&[&args[..], extra].concat());
        let log = fs::read_to_string(files.path("log.json")).unwrap();
        let log: Vec<serde_json::Value> = serde_json::from_str(&log).unwrap();
        assert_eq!(log.len(), 3, "{extra:?}");
        assert_eq!(log[0]["type"], "InlineNotRendered");
        assert_eq!(log[0]["contents"]["c"], serde_json::json!(["foo", "x"]));
        assert_eq!(log[1]["type"], "NoLangSpecified");
        assert_eq!(log[2]["fallback"], "a");
        // Nothing of this is a warning.
        assert!(output.status.success(), "{extra:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    assert_eq!(run(&["--fail-if-warnings"]), "");
    assert_eq!(run(&["--verbose", "--quiet"]), "");
    assert_eq!(
        run(&["--verbose", "--fail-if-warnings"]),
        "folioforge: info: Not rendering RawInline (Format \"foo\") \"x\"\n\
         folioforge: info: No value for 'lang' was specified in the metadata.\n  \
         It is recommended that lang be specified for this format.\n\
         folioforge: info: This document format requires a nonempty <title> element.\n  \
         Defaulting to 'a' as the title.\n  \
         To specify a title, use --variable pagetitle=\"...\".\n"
    );
}

#[test]
fn the_default_template_goes_to_the_output_named_before_it() {
    let files = Workspace::new("print-template", &[]);
    let template = include_str!("../../folio-formats/templates/default.latex");
    assert_eq!(files.text(&["-D", "latex", "-o", "a.tex"]), template);
    assert!(!files.path("a.tex").exists());
    assert_eq!(files.text(&["-o", "a.tex", "-Dlatex", "-D", "html"]), "");
    assert_eq!(fs::read_to_string(files.path("a.tex")).unwrap(), template);
    // What comes after a list or a template does not count.
    let list = files.text(&["--list-output-formats", "--columns=0"]);
    assert!(list.starts_with("ansi\n"));
    // A conversion makes the directories of its output, this does not.
    let output = files.run(&["-o", "new/a.tex", "-Dlatex"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(!files.path("new").exists());
    let output = files.run(&["-D", "pptx"]);
    assert_eq!(output.status.code(), Some(97));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "folioforge: Could not find data file 'templates/default.pptx'\n"
    );
}

#[test]
fn output_that_nobody_reads_is_no_failure() {
    let directory = temp_path("closed-pipe");
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("a.md"), "low tide\n\n".repeat(20_000)).unwrap();
    for arguments in [
        &["--list-output-formats"][..],
        &["--list-extensions"],
        &["--dump-args", "a.md"],
        &["--help"],
        &["--version"],
        &["a.md", "-t", "plain"],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = isolated_command(&directory)
            .current_dir(&directory)
            .args(arguments)
            .stdout(writer)
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{arguments:?}: {errors}");
        assert!(errors.is_empty(), "{arguments:?}: {errors}");
    }
    fs::remove_dir_all(directory).unwrap();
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
        (
            &["-t", "docx", "--reference-doc=http://localhost/a.docx"],
            61,
        ),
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
        ("tab-stop: 0", 0),
        ("tab-stop: -4", 0),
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
        (["-B", "HTTPS://localhost/x"], 61),
        (["-A", "//localhost/x"], 61),
        // An absolute path on Windows, where its absence is an ordinary failure.
        (["-A", "c:/x"], if cfg!(windows) { 1 } else { 99 }),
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

/// The shell has opened the file, so no link leads out of a directory.
#[cfg(unix)]
#[test]
fn a_metadata_file_can_be_the_standard_input_from_a_file() {
    let files = Workspace::new(
        "redirected-metadata",
        &[("a.md", "a\n"), ("sub/m.yaml", "quay: low *tide*\n")],
    );
    for name in ["/dev/stdin", "/dev/fd/0"] {
        let output = isolated_command(&files.0)
            .current_dir(&files.0)
            .args(["a.md", "-s", "-t", "markdown", "--metadata-file", name])
            .stdin(fs::File::open(files.path("sub/m.yaml")).unwrap())
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "---\nquay: low *tide*\n---\n\na\n",
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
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

/// The name of the output and the format decide together how a PDF is made.
/// Source text never goes into a file that is called one.
#[cfg(unix)]
#[test]
fn a_pdf_file_is_made_from_the_requested_format_or_refused() {
    let files = Workspace::new(
        "pdf-source",
        &[
            ("a.md", "# Head\n\ntext\n"),
            (
                "raw.md",
                "text\n\n```{=beamer}\n\\input{x}\n```\n\n```{=ms}\n.so x\n```\n",
            ),
        ],
    );
    // The stub keeps its input beside itself.
    let stub = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../folio-formats/tests/compat/pdf/writer/engine-success.sh");
    let engine = |name: &str| {
        let path = files.path(name);
        std::os::unix::fs::symlink(&stub, &path).unwrap();
        format!("--pdf-engine={}", path.display())
    };
    let tex = engine("pdflatex");
    let tex_dev = engine("pdflatex-dev");
    let lua_dev = engine("lualatex-dev");
    let html = engine("weasyprint");
    let typst = engine("typst");
    for (engine, format, expected) in [
        (&tex, "latex", "\\section{Head}"),
        (&tex, "latex-smart", "\\section{Head}"),
        (&tex, "beamer", "\\begin{frame}{Head}"),
        (&tex_dev, "latex", "\\section{Head}"),
        (&lua_dev, "beamer", "\\begin{frame}{Head}"),
        (&html, "html", "<h1 id=\"head\">Head</h1>"),
        (&typst, "typst", "= Head"),
    ] {
        for output in ["a.pdf", "b.PDF"] {
            let status = isolated_command(&files.0)
                .current_dir(&files.0)
                // The stub copies files.
                .env("PATH", "/usr/bin:/bin")
                .args(["a.md", "-t", format, engine, "-o", output])
                .status()
                .unwrap();
            assert!(status.success(), "{format} {output}");
            let pdf = fs::read(files.path(output)).unwrap();
            assert!(pdf.starts_with(b"%PDF-"), "{format} {output}");
        }
        let source = fs::read_to_string(files.path("input.log")).unwrap();
        assert!(source.contains(expected), "{format}: {source}");
        fs::remove_file(files.path("input.log")).unwrap();
    }
    for (args, status) in [
        (&["a.md", "-t", "rst"][..], 4),
        (&["none.md", "-t", "html4"], 4),
        (&["a.md", "-t", "docx"], 4),
        (&["a.md", "-t", "pdf+smart"], 4),
        (&["a.md", "-t", "html", &tex], 4),
        (&["a.md", "-t", "ms", &typst], 4),
        (&["a.md", "-t", "latex+nonesuch"], 23),
        (
            &["a.md", "-t", "context", "--pdf-engine=/nonesuch/context"],
            47,
        ),
        // Raw markup of the format that the engine reads would be executed.
        (&["raw.md", "-t", "beamer", &tex], 1),
        (&["raw.md", "-t", "ms", "--pdf-engine=/nonesuch/groff"], 1),
    ] {
        let output = files.run(&[args, &["-o", "c.pdf"]].concat());
        assert_eq!(output.status.code(), Some(status), "{args:?}");
        assert!(!files.path("c.pdf").exists(), "{args:?}");
    }
    assert!(!files.path("input.log").exists());
    let upper = files.run(&["a.md", "-t", "PDF", "-o", "c.txt"]);
    assert_eq!(upper.status.code(), Some(22));
}

#[test]
fn writers_that_make_no_pdf_ignore_its_engine() {
    let files = Workspace::new(
        "pdf-engine-ignored",
        &[
            ("a.md", "# Head\n"),
            ("d.yaml", "to: latex\npdf-engine: xelatex\n"),
        ],
    );
    let latex = files.text(&["a.md", "-t", "latex"]);
    assert_eq!(
        files.text(&["a.md", "-t", "latex", "--pdf-engine=xelatex"]),
        latex
    );
    assert_eq!(files.text(&["a.md", "-d", "d.yaml"]), latex);
    for format in ["beamer", "html", "rst", "typst", "context"] {
        assert_eq!(
            files.text(&["a.md", "-t", format, "--pdf-engine=xelatex"]),
            files.text(&["a.md", "-t", format])
        );
    }
}

#[test]
fn numbers_of_defaults_files_have_the_text_of_the_reference() {
    let files = Workspace::new("numbers", &[("a.md", "text"), ("t.tpl", "$v$|$m$")]);
    for (number, variable, metadata) in [
        ("1e3", "1000", "1000"),
        ("1.0", "1", "1"),
        ("-0.0", "0", "0"),
        ("007", "7", "7"),
        ("0b11", "0b11", "0b11"),
        ("\"007\"", "007", "007"),
        ("0.1", "0.1", "0.1"),
        ("-1.5e-3", "-1.5e-3", "-1.5e-3"),
        ("9999999.5", "9999999.5", "9999999.5"),
        ("12345678.9", "1.23456789e7", "1.23456789e7"),
        ("1e18", "1000000000000000000", "1000000000000000000"),
        ("1.5e20", "150000000000000000000", "1.5e20"),
        ("-1e19", "-10000000000000000000", "-1.0e19"),
        (
            "9223372036854775807",
            "9223372036854775807",
            "9223372036854775807",
        ),
        (
            "9223372036854775808",
            "9223372036854775808",
            "9.223372036854775808e18",
        ),
        (
            "0x10000000000000000",
            "18446744073709551616",
            "1.8446744073709551616e19",
        ),
        (
            "0.1234567890123456789",
            "0.12345678901234568",
            "0.1234567890123456789",
        ),
        ("!!float 5", "5", "5"),
        (".inf", "+inf", "+inf"),
        (".nan", "", ""),
    ] {
        let defaults = format!("variables: {{v: {number}}}\nmetadata: {{m: {number}}}\n");
        fs::write(files.path("d.yaml"), defaults).unwrap();
        assert_eq!(
            files.text(&["a.md", "-d", "d.yaml", "--template=t.tpl"]),
            format!("{variable}|{metadata}"),
            "{number}"
        );
    }
}

#[test]
fn a_defaults_file_names_the_output_only_as_output_file() {
    let files = Workspace::new(
        "output-key",
        &[
            ("a.md", "text"),
            ("good.yaml", "output-file: a.txt\nnumber-offset: [1e0]\n"),
            ("bad.yaml", "output: b.txt\n"),
        ],
    );
    files.text(&["a.md", "-d", "good.yaml"]);
    assert!(files.path("a.txt").is_file());
    let output = files.run(&["a.md", "-d", "bad.yaml"]);
    assert_eq!(output.status.code(), Some(64));
    assert!(!files.path("b.txt").exists());
}

/// Files beside and outside the directory that commands run in.
fn nested_workspace(label: &str) -> Workspace {
    let files = Workspace::new(
        label,
        &[
            ("doc/gone.md", "![Swatch](gone.png)\n"),
            ("doc/outside.md", "![Swatch](../shared/x.png)\n"),
            ("doc/plain.md", "text\n"),
            ("doc/math.md", "$x$\n"),
            (
                "doc/style.md",
                "---\ncss: ../shared/s.css\n---\n\n![x](../shared/x.png)\n",
            ),
            ("doc/type.md", "![Swatch](noext)\n"),
            ("doc/noext", "x"),
            ("shared/s.css", "p { color: teal }\n@import \"t.css\";\n"),
            ("shared/t.css", "q { color: plum }\n"),
            ("shared/k.js", "var gauge = 1;\n"),
        ],
    );
    fs::write(files.path("shared/x.png"), base64_png()).unwrap();
    files
}

fn run_in(directory: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let output = isolated_command(directory)
        .current_dir(directory)
        .args(args)
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn images_that_are_missing_or_refused_draw_warnings() {
    let files = nested_workspace("unavailable-images");
    let directory = files.path("doc");
    for (input, format, status, reason) in [
        ("gone.md", "fb2", 0, "gone.png: resource was not found"),
        ("gone.md", "icml", 0, "gone.png: resource was not found"),
        ("outside.md", "fb2", 0, "resource resolves outside"),
        ("outside.md", "icml", 0, "resource resolves outside"),
        ("outside.md", "ipynb", 0, "resource resolves outside"),
        ("outside.md", "pptx", 0, "outside the directories"),
        ("type.md", "fb2", 0, "Could not determine mime type"),
        ("type.md", "icml", 0, "Could not determine image size"),
        // Pandoc stops here too.
        ("gone.md", "ipynb", 99, "not found in resource path"),
        ("gone.md", "pptx", 99, "not found in resource path"),
    ] {
        let args = [input, "-t", format, "-o", "out.bin"];
        let (found, _, messages) = run_in(&directory, &args);
        assert_eq!(found, Some(status), "{input} {format}: {messages}");
        assert_eq!(messages.lines().count(), 1, "{input} {format}: {messages}");
        assert!(messages.contains(reason), "{input} {format}: {messages}");
        if status == 0 {
            let (found, ..) = run_in(&directory, &[&args[..], &["--fail-if-warnings"]].concat());
            assert_eq!(found, Some(3), "{input} {format}");
        }
    }
    let (_, notebook, _) = run_in(&directory, &["outside.md", "-t", "ipynb"]);
    assert!(notebook.contains("../shared/x.png"), "{notebook}");
    assert!(!notebook.contains("attachment"), "{notebook}");
}

/// The user may name any file. A document may not, nor may the stylesheet.
#[test]
fn pages_embed_files_outside_the_roots_only_if_the_user_names_them() {
    let files = nested_workspace("user-files");
    let directory = files.path("doc");
    let page = |args: &[&str]| run_in(&directory, &[&["-s", "--embed-resources"], args].concat());
    for args in [
        ["plain.md", "-c", "../shared/s.css"],
        ["plain.md", "-V", "css=../shared/s.css"],
        ["plain.md", "-M", "css=../shared/s.css"],
    ] {
        let (status, page, messages) = page(&args);
        assert_eq!(status, Some(0), "{args:?}");
        assert!(page.contains("color: teal"), "{args:?}: {messages}");
        assert!(!page.contains("color: plum"), "{args:?}");
        assert!(messages.contains("../shared/t.css"), "{args:?}: {messages}");
    }
    let (_, script, _) = page(&["math.md", "--math-method=mathjax:../shared/k.js"]);
    assert!(script.contains("var gauge = 1;"), "{script}");
    let (status, page, messages) = page(&["style.md"]);
    assert_eq!(status, Some(0));
    assert!(page.contains("href=\"../shared/s.css\""));
    assert!(page.contains("src=\"../shared/x.png\""));
    assert!(!page.contains("color: teal"));
    assert_eq!(messages.lines().count(), 2, "{messages}");
}

#[test]
fn math_that_needs_layout_draws_a_warning_without_a_reason() {
    let files = Workspace::new("plain-math", &[("a.md", "$\\frac{a}{b}$\n")]);
    let output = files.run(&["a.md", "--math-method=plain", "--log=log.json"]);
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "folioforge: warning: a.md: Could not convert TeX math \\frac{a}{b}, rendering as TeX\n"
    );
    let log = fs::read_to_string(files.path("log.json")).unwrap();
    let log: serde_json::Value = serde_json::from_str(&log).unwrap();
    assert_eq!(log[0]["type"], "CouldNotConvertTeXMath");
    assert_eq!(log[0]["contents"], "\\frac{a}{b}");
    assert_eq!(log[0]["message"], "");
}

#[test]
fn a_mistake_in_a_formula_stands_below_the_warning() {
    let files = Workspace::new("formula-mistake", &[("a.md", "$x \\foo$\n")]);
    let output = files.run(&["a.md", "--log=log.json"]);
    let expected =
        r#"expecting "%", "\\label", "\\tag", "\\nonumber", whitespace or "\\allowbreak""#;
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!(
            "folioforge: warning: a.md: Could not convert TeX math x \\foo, rendering as TeX:\n  \
             x \\foo\n        ^\n  unexpected control sequence \\foo\n  {expected}\n"
        )
    );
    let log = fs::read_to_string(files.path("log.json")).unwrap();
    let log: serde_json::Value = serde_json::from_str(&log).unwrap();
    assert_eq!(
        log[0]["message"],
        format!("x \\foo\n      ^\nunexpected control sequence \\foo\n{expected}")
    );
}

#[test]
fn a_highlighting_style_goes_to_the_output_named_before_it() {
    let files = Workspace::new("print-style", &[]);
    let theme = files.text(&["--print-highlight-style=kate"]);
    assert_eq!(
        files.text(&["-o", "a.theme", "--print-highlight-style=kate"]),
        ""
    );
    assert_eq!(fs::read_to_string(files.path("a.theme")).unwrap(), theme);
    // What it prints can be read again.
    let again = files.text(&["--print-highlight-style=a.theme", "-o", "b.theme"]);
    assert_eq!(again, theme);
    assert!(!files.path("b.theme").exists());
    // Pandoc makes a file of the name `-`, but it means standard output.
    assert_eq!(
        files.text(&["-o", "-", "--print-highlight-style=kate"]),
        theme
    );
    let output = files.run(&["-o", "new/a.theme", "--print-highlight-style=kate"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(!files.path("new").exists());
    assert_eq!(
        files.text(&["-o", "c", "--list-extensions=json"]),
        "-east_asian_line_breaks\n"
    );
    assert!(!files.path("c").exists());
}

fn repository_file(path: &str) -> Vec<u8> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::read(root.join(path)).unwrap()
}

fn package_part(package: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(package)).unwrap();
    let mut text = String::new();
    let mut part = archive.by_name(name).unwrap();
    std::io::Read::read_to_string(&mut part, &mut text).unwrap();
    text
}

#[test]
fn a_broken_reference_document_fails_with_its_own_status() {
    let files = Workspace::new("broken-reference", &[("a.md", "a\n"), ("broken", "x\n")]);
    let reference = repository_file("tests/compat/docx/writer/reference.docx");
    fs::write(files.path("half"), &reference[..reference.len() / 2]).unwrap();
    for format in ["docx", "odt", "fodt", "pptx"] {
        for name in ["broken", "half"] {
            let option = format!("--reference-doc={name}");
            let output = files.run(&["a.md", "-t", format, &option, "-o", "out"]);
            assert_eq!(output.status.code(), Some(64), "{format} {name}");
            assert!(!files.path("out").exists(), "{format} {name}");
        }
    }
    // Pandoc has nothing to put in place of the styles of a flat document.
    fs::write(files.path("reference.docx"), &reference).unwrap();
    let output = files.run(&["a.md", "-t", "fodt", "--reference-doc=reference.docx"]);
    assert_eq!(output.status.code(), Some(63));
}

#[test]
fn a_reference_document_of_another_type_leaves_the_default_styles() {
    let files = Workspace::new("other-reference", &[("a.md", "# A\n\nb\n")]);
    for (format, path, part) in [
        (
            "docx",
            "crates/folio-formats/tests/compat/odf/writer/styles.odt",
            "word/styles.xml",
        ),
        (
            "odt",
            "tests/compat/docx/writer/reference.docx",
            "styles.xml",
        ),
        (
            "pptx",
            "tests/compat/docx/writer/reference.docx",
            "ppt/slideMasters/slideMaster1.xml",
        ),
    ] {
        fs::write(files.path("other"), repository_file(path)).unwrap();
        let convert = |option: &[&str]| {
            let output = files.run(&[&["a.md", "-t", format], option].concat());
            assert!(output.status.success(), "{format}");
            package_part(&output.stdout, part)
        };
        assert_eq!(
            convert(&["--reference-doc=other"]),
            convert(&[]),
            "{format}"
        );
    }
}

#[test]
fn a_reference_document_among_the_data_files_is_the_default_one() {
    let files = Workspace::new("installed-reference", &[("a.md", "a\n")]);
    let data = "crates/folio-formats/tests/compat/options/office-data";
    let installed = files.path(".local/share/pandoc");
    fs::create_dir_all(&installed).unwrap();
    fs::create_dir_all(files.path("data")).unwrap();
    let reference = repository_file(&format!("{data}/reference.docx"));
    fs::write(installed.join("reference.docx"), &reference).unwrap();
    let convert = |options: &[&str]| {
        let output = files.run(&[&["a.md", "-t", "docx"], options].concat());
        assert!(output.status.success(), "{options:?}");
        package_part(&output.stdout, "word/styles.xml").contains("Palatino")
    };
    if !cfg!(windows) {
        assert!(convert(&[]));
    }
    assert!(!convert(&["--data-dir=data"]));
    fs::write(files.path("data/reference.docx"), &reference).unwrap();
    assert!(convert(&["--data-dir=data"]));
    assert!(!convert(&["--data-dir=data", "--sandbox"]));
    // A name given with the option is not looked for there.
    let output = files.run(&[
        "a.md",
        "-t",
        "docx",
        "--data-dir=data",
        "--reference-doc=reference.docx",
    ]);
    assert_eq!(output.status.code(), Some(99));
    fs::write(files.path("data/reference.docx"), "x").unwrap();
    let output = files.run(&["a.md", "-t", "docx", "--data-dir=data"]);
    assert_eq!(output.status.code(), Some(64));
}

/// Only the user may name a pipe: a document that does could take what is
/// meant for something else.
#[cfg(unix)]
#[test]
fn pages_embed_a_stylesheet_from_a_pipe_that_the_user_names() {
    let files = Workspace::new(
        "piped-stylesheet",
        &[
            ("a.md", "a\n"),
            ("b.html", "<link rel=\"stylesheet\" href=\"/dev/stdin\">"),
            ("s.css", "b { color: teal }\n"),
        ],
    );
    let run = |arguments: &[&str], input: std::process::Stdio| {
        isolated_command(&files.0)
            .current_dir(&files.0)
            .arg("--embed-resources")
            .args(arguments)
            .stdin(input)
            .output()
            .unwrap()
    };
    let named = ["-s", "a.md", "-c", "/dev/stdin"];
    let expected = "<style type=\"text/css\">b { color: teal }\n</style>";
    let redirected = fs::File::open(files.path("s.css")).unwrap();
    let output = run(&named, redirected.into());
    assert!(String::from_utf8_lossy(&output.stdout).contains(expected));

    let (reader, mut writer) = std::io::pipe().unwrap();
    std::io::Write::write_all(&mut writer, b"b { color: teal }\n").unwrap();
    drop(writer);
    let output = run(&named, reader.into());
    assert!(String::from_utf8_lossy(&output.stdout).contains(expected));

    let redirected = fs::File::open(files.path("s.css")).unwrap();
    let output = run(&["b.html"], redirected.into());
    assert!(!String::from_utf8_lossy(&output.stdout).contains("teal"));
}

/// The `file:` address of a path; one of Windows starts with a drive letter.
fn file_address(path: &Path) -> String {
    let path = path.to_str().unwrap().replace('\\', "/");
    format!("file:///{}", path.trim_start_matches('/'))
}

/// A bibliography in JSON with one book, as a `data:` address holds it.
const QUAY: &str = "%5B%7B%22id%22:%22a%22,%22type%22:%22book%22,%22title%22:%22Quay%22%7D%5D";
const STYLE: &str = r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0"><info><title>A</title><id>x</id></info><citation><layout prefix="{" suffix="}"><text variable="title"/></layout></citation></style>"#;

#[test]
fn templates_and_included_files_can_be_named_by_address() {
    let files = Workspace::new(
        "option-addresses",
        &[
            ("in.md", "text\n"),
            ("sub/quay.html", "quay"),
            ("sub/page.html", "$include-before$|$body$"),
            (
                "d.yaml",
                "include-before-body: ['data:,one ', 'file:sub/quay.html']\n\
                 template: 'data:,$include-before$|$body$'\n",
            ),
        ],
    );
    let address = |name: &str| file_address(&files.path(name));
    let quay = address("sub/quay.html");
    let page = address("sub/page.html");
    let with_host = quay.replacen("file://", "file://elsewhere", 1);
    for name in [&quay, &with_host, &format!("{quay}?a#b")] {
        let text = files.text(&["--template", &page, "-B", name, "in.md"]);
        assert_eq!(text, "quay|<p>text</p>", "{name}");
    }
    // These come after what the defaults file names.
    let text = files.text(&["-d", "d.yaml", "-B", &quay, "in.md"]);
    assert_eq!(text, "one quayquay|<p>text</p>");

    let status = |arguments: &[&str]| {
        let output = files.run(&[arguments, &["in.md"]].concat());
        output.status.code()
    };
    for (option, name, expected) in [
        ("-B", address("sub/none.html"), 1),
        ("-A", address("sub"), 1),
        ("-H", "file:none.html".to_owned(), 99),
        ("-H", "file:sub".to_owned(), 99),
        ("-B", address("sub/%zz.html"), 99),
        ("-A", "data:,%zz".to_owned(), 99),
        ("-A", "data:,%E9".to_owned(), 92),
        ("--template", address("sub/none.html"), 97),
        ("--template", "data:text/x.y,$if(".to_owned(), 5),
        ("--template", "data:,%zz".to_owned(), 97),
        ("--metadata-file", "data:,x".to_owned(), 98),
        ("--metadata-file", address("d.yaml"), 98),
    ] {
        assert_eq!(status(&[option, &name]), Some(expected), "{option} {name}");
    }
    // The first file that is wrong counts.
    let arguments = ["-B", "none.html", "-A", "data:,%E9"];
    assert_eq!(status(&arguments), Some(99));
}

#[test]
fn a_name_without_an_extension_is_tried_as_it_is_first() {
    let files = Workspace::new(
        "template-names",
        &[
            ("in.md", "text\n"),
            ("page", "own"),
            ("page.html", "extended"),
            ("broken", "$if("),
            ("broken.html", "extended"),
        ],
    );
    assert_eq!(files.text(&["--template", "page", "in.md"]), "own");
    assert_eq!(files.text(&["--template", "broken", "in.md"]), "extended");
}

#[test]
fn styles_and_bibliographies_can_be_named_by_address() {
    let files = Workspace::new(
        "citation-addresses",
        &[
            ("in.md", "[@a]\n"),
            ("sub/style.csl", STYLE),
            ("sub/a.bib", "@book{a, title={Knots}}\n"),
        ],
    );
    let address = |name: &str| file_address(&files.path(name));
    let run = |options: &[&str]| files.run(&[&["-C", "-t", "plain"], options, &["in.md"]].concat());
    let data = format!("data:application/json,{QUAY}");
    let style = address("sub/style.csl");
    for (bibliography, expected) in [
        (data.as_str(), "{Quay}"),
        (&address("sub/a.bib"), "{Knots}"),
    ] {
        // Without its extension the style is found too.
        for style in [style.as_str(), style.trim_end_matches(".csl")] {
            let output = run(&["--csl", style, "--bibliography", bibliography]);
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(text.starts_with(expected), "{style} {bibliography}: {text}");
        }
    }
    for (option, name, expected) in [
        ("--csl", address("sub/none.csl"), 1),
        ("--csl", "file:none.csl".to_owned(), 99),
        ("--csl", "data:,x".to_owned(), 4),
        ("--csl", "data:,%E9".to_owned(), 92),
        ("--bibliography", address("sub/none.bib"), 1),
        ("--bibliography", "file:none.bib".to_owned(), 99),
        ("--bibliography", "data:application/json,x".to_owned(), 25),
        ("--bibliography", format!("data:text/plain,{QUAY}"), 4),
        ("--bibliography", "data:,%zz".to_owned(), 99),
        ("--citation-abbreviations", "data:,x".to_owned(), 24),
    ] {
        let status = run(&[option, &name]).status.code();
        assert_eq!(status, Some(expected), "{option} {name}");
    }
}

/// The user may name any file. An address gives a document no such right.
#[test]
fn a_document_cannot_name_files_outside_its_directories_by_address() {
    let files = Workspace::new(
        "document-addresses",
        &[
            ("doc/in.md", "[@a]\n"),
            ("doc/own.bib", "@book{a, title={Quay}}\n"),
            ("outside/a.bib", "@book{a, title={Hidden}}\n"),
            ("outside/style.csl", STYLE),
            ("outside/a.png", "hidden"),
        ],
    );
    let directory = files.path("doc");
    let outside = file_address(&files.path("outside/a.bib"));
    let own = file_address(&files.path("doc/own.bib"));
    let write = |field: &str, name: &str| {
        let text = format!("---\n{field}: \"{name}\"\nnocite: '@*'\n---\n\n[@a]\n");
        fs::write(directory.join("named.md"), text).unwrap();
    };
    let named_input = file_address(&files.path("doc/named.md"));
    for name in [
        outside.as_str(),
        "file:../outside/a.bib",
        "%2e%2e/outside/a.bib",
    ] {
        write("bibliography", name);
        // The address of the document itself changes nothing.
        for input in ["named.md", &named_input] {
            let (status, page, messages) = run_in(&directory, &["-C", input]);
            assert_eq!(status, Some(1), "{name}: {messages}");
            assert!(messages.contains("outside"), "{name}: {messages}");
            assert!(!page.contains("Hidden"), "{name}");
        }
    }
    write("csl", &file_address(&files.path("outside/style.csl")));
    assert_eq!(run_in(&directory, &["-C", "named.md"]).0, Some(1));

    // What lies in its own directory, and what the user names, is read.
    let data = format!("data:application/json,{QUAY}");
    for name in [own, data] {
        write("bibliography", &name);
        let (status, page, messages) = run_in(&directory, &["-C", "named.md"]);
        assert_eq!(status, Some(0), "{name}: {messages}");
        assert!(page.contains("Quay"), "{name}: {page}");
    }
    let (_, page, _) = run_in(&directory, &["-C", "--bibliography", &outside, "in.md"]);
    assert!(page.contains("Hidden"), "{page}");

    let image = file_address(&files.path("outside/a.png"));
    fs::write(directory.join("image.md"), format!("![x]({image})\n")).unwrap();
    let input = file_address(&directory.join("image.md"));
    let (_, page, messages) = run_in(&directory, &["--embed-resources", &input]);
    assert!(page.contains(&image), "{page}");
    assert!(messages.contains("Could not fetch"), "{messages}");
}

#[test]
fn an_input_can_be_a_file_address_but_not_data() {
    let files = Workspace::new(
        "input-addresses",
        &[
            ("sub/in.md", "*text*\n"),
            ("sub/page.html", "<b>text</b>\n"),
            ("sub/outer.rst", ".. include:: inner.rst\n"),
            ("sub/inner.rst", "beside\n"),
            ("inner.rst", "elsewhere\n"),
            ("a b.md", "text\n"),
            ("d.yaml", "input-files: ['file:sub/in.md']\n"),
        ],
    );
    let address = |name: &str| file_address(&files.path(name));
    let markdown = address("sub/in.md");
    for name in [
        markdown.as_str(),
        "file:sub/in.md",
        &markdown.replacen("file://", "FILE://elsewhere", 1),
        &format!("{markdown}?a.html"),
    ] {
        assert_eq!(files.text(&[name]), "<p><em>text</em></p>\n", "{name}");
    }
    assert_eq!(files.text(&["-d", "d.yaml"]), "<p><em>text</em></p>\n");
    // The format comes from the path.
    let page = files.text(&[&address("sub/page.html")]);
    assert_eq!(page, "<strong>text</strong>\n");
    // The document keeps the name that was given.
    let name = files.text(&["--template=data:,$sourcefile$", &markdown]);
    assert_eq!(name, markdown);

    // The reference finds no files beside such an input, nor takes others.
    let output = files.run(&[&address("sub/outer.rst")]);
    assert_eq!(output.status.code(), Some(0));
    let page = String::from_utf8(output.stdout).unwrap();
    assert!(!page.contains("beside") && !page.contains("elsewhere"));
    let messages = String::from_utf8(output.stderr).unwrap();
    assert!(messages.contains("Could not load include file inner.rst"));

    for (name, expected) in [
        (address("sub/none.md"), 1),
        (address("sub"), 1),
        ("file:none.md".to_owned(), 1),
        ("file:a%20b.md".to_owned(), 1),
        ("file:a b.md".to_owned(), 1),
        ("data:text/markdown,text".to_owned(), 1),
        ("http://localhost/in.md".to_owned(), 61),
    ] {
        let status = files.run(&[&name]).status.code();
        assert_eq!(status, Some(expected), "{name}");
    }
}
