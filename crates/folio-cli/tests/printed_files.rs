//! `--completion`, `--bash-completion` and `--print-default-data-file`. Exit
//! statuses and messages were observed with Pandoc 3.14.

mod common;

use common::{isolated_command, temp_path};
use std::collections::BTreeSet;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Directory(PathBuf);

impl Directory {
    fn new(label: &str) -> Self {
        let root = temp_path(label);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn run(&self, args: &[&str]) -> Output {
        isolated_command(&self.0)
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }

    fn printed(&self, args: &[&str]) -> Vec<u8> {
        let output = self.run(args);
        let messages = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args:?}: {messages}");
        assert_eq!(messages, "", "{args:?}");
        output.stdout
    }

    fn text(&self, args: &[&str]) -> String {
        String::from_utf8(self.printed(args)).unwrap()
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn failure(output: &Output) -> (Option<i32>, String) {
    assert!(output.stdout.is_empty());
    let message = String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n");
    (output.status.code(), message)
}

/// Long and short names of the options that `--help` lists.
fn option_names(help: &str) -> BTreeSet<String> {
    help.lines()
        .filter(|line| line.starts_with("  -"))
        .flat_map(|line| line.split(", "))
        .map(|name| {
            let end = name.trim().find(['=', '[', ' ']);
            name.trim()[..end.unwrap_or(name.trim().len())].to_owned()
        })
        .collect()
}

#[test]
fn completion_scripts_have_every_option_and_format() {
    let directory = Directory::new("completion");
    let names = option_names(&directory.text(&["--help"]));
    assert!(names.contains("--completion") && names.contains("-t"));
    let formats = directory.text(&["--list-output-formats"]);
    let files = [
        "templates/default.latex",
        "reference.docx",
        "'docx/[Content_Types].xml'",
    ];
    for shell in ["bash", "zsh", "fish"] {
        let script = directory.text(&[&format!("--completion={shell}")]);
        for name in &names {
            let written = match (shell, name.strip_prefix("--")) {
                ("fish", Some(long)) => format!(" -l {long} "),
                ("fish", None) => format!(" -s {} ", &name[1..]),
                ("zsh", _) => format!("'*{name}"),
                _ => format!(" {name}"),
            };
            assert!(script.contains(&written), "{shell}: {name}");
        }
        let words: BTreeSet<_> = script
            .split(|c: char| c.is_whitespace() || "(){}'".contains(c))
            .collect();
        for format in formats.lines() {
            assert!(words.contains(format), "{shell}: {format}");
        }
        for file in files {
            let file = match shell {
                "zsh" => file.replace('\'', "'\\''"),
                "fish" => file.replace('\'', "\\'"),
                _ => file.to_owned(),
            };
            assert!(script.contains(&file), "{shell}: {file}");
        }
        assert!(!script.contains("pandoc"), "{shell}");
    }
}

#[test]
fn a_completion_script_goes_to_standard_output_only() {
    let directory = Directory::new("completion-output");
    let bash = directory.text(&["--completion=bash"]);
    assert_eq!(
        directory.text(&["-o", "a", "--completion=bash", "--columns=0"]),
        bash
    );
    assert!(!directory.0.join("a").exists());
    let deprecated = directory.run(&["--bash-completion"]);
    assert_eq!(deprecated.status.code(), Some(0));
    assert_eq!(String::from_utf8(deprecated.stdout).unwrap(), bash);
    assert_eq!(
        String::from_utf8_lossy(&deprecated.stderr),
        "folioforge: warning: Deprecated: --bash-completion. Use --completion=bash instead.\n"
    );
    for shell in ["csh", "", "BASH"] {
        let output = directory.run(&[&format!("--completion={shell}")]);
        let message = format!(
            "folioforge: Unknown completion shell '{shell}'.  Expected one of: bash, zsh, fish.\n"
        );
        assert_eq!(failure(&output), (Some(6), message));
    }
}

/// The program of this name, if the machine has it.
fn shell(name: &str) -> Option<PathBuf> {
    ["/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"]
        .iter()
        .map(|directory| Path::new(directory).join(name))
        .find(|path| cfg!(unix) && path.is_file())
}

/// What the program prints for a script, in a directory with two files.
fn completions(directory: &Directory, program: &Path, script: &str) -> Vec<String> {
    let output = Command::new(program)
        .env_clear()
        .env("HOME", &directory.0)
        .env("PATH", "/usr/bin:/bin")
        .current_dir(&directory.0)
        .args(["-c", script])
        .output()
        .unwrap();
    let messages = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{script}: {messages}");
    let text = String::from_utf8(output.stdout).unwrap();
    text.lines().map(str::to_owned).collect()
}

#[test]
fn bash_completes_options_and_their_values() {
    let Some(bash) = shell("bash") else {
        return;
    };
    let directory = Directory::new("bash");
    fs::write(directory.0.join("a b.md"), "").unwrap();
    fs::create_dir(directory.0.join("a dir")).unwrap();
    let script = directory.text(&["--completion=bash"]);
    fs::write(directory.0.join("script"), script).unwrap();
    // Bash gives an equals sign as a word of its own.
    for (words, expected) in [
        ("--to = revea", &["revealjs"][..]),
        ("--to =", &["html"]),
        ("-t revea", &["revealjs"]),
        ("--write vimd", &["vimdoc"]),
        ("--to=revea", &["--to=revealjs"]),
        ("--compl", &["--completion"]),
        ("--completion = ''", &["bash", "zsh", "fish"]),
        ("--toc = t", &["true"]),
        (
            "--print-default-data-file = docx/[",
            &["docx/[Content_Types].xml"],
        ),
        ("--template 'a '", &["a b.md", "a dir"]),
        ("--data-dir 'a '", &["a dir"]),
        ("--toc 'a '", &["a b.md", "a dir"]),
        ("-- --to", &[]),
        ("--metadata = x", &[]),
    ] {
        let line = format!(
            "source ./script; COMP_WORDS=(folioforge {words}); COMP_CWORD=$((${{#COMP_WORDS[@]}} - 1)); \
             _folioforge; for word in ${{COMPREPLY[@]+\"${{COMPREPLY[@]}}\"}}; do echo \"$word\"; done"
        );
        let found = completions(&directory, &bash, &line);
        if words == "--to =" {
            assert!(found.contains(&expected[0].to_owned()), "{found:?}");
            assert!(found.len() > 50, "{found:?}");
            continue;
        }
        let found: BTreeSet<_> = found.iter().map(String::as_str).collect();
        assert_eq!(found, expected.iter().copied().collect(), "{words}");
    }
}

/// Without `compopt`, only "filenames" makes bash quote the names of files.
/// A name like `x;touch y` would run as a command otherwise.
#[test]
fn bash_without_compopt_quotes_the_names_of_files() {
    let Some(bash) = shell("bash") else {
        return;
    };
    let directory = Directory::new("bash-without-compopt");
    let script = directory.text(&["--completion=bash"]);
    fs::write(directory.0.join("script"), script).unwrap();
    let line = "enable -n compopt 2>/dev/null; source ./script; complete -p folioforge";
    assert_eq!(
        completions(&directory, &bash, line),
        ["complete -o filenames -F _folioforge folioforge"]
    );
}

#[test]
fn zsh_and_fish_accept_their_scripts() {
    let directory = Directory::new("zsh-fish");
    for name in ["zsh", "fish"] {
        let script = directory.text(&[&format!("--completion={name}")]);
        fs::write(directory.0.join(name), script).unwrap();
    }
    if let Some(zsh) = shell("zsh") {
        // `-f` keeps the files of the user out, `-n` only reads the script.
        let status = Command::new(zsh)
            .args(["-f", "-n"])
            .arg(directory.0.join("zsh"))
            .status()
            .unwrap();
        assert!(status.success());
    }
    if let Some(fish) = shell("fish") {
        let line = "source ./fish; complete -C 'folioforge --to=revea'; complete -C 'folioforge --print-default-data-file docx/[C'";
        let found = completions(&directory, &fish, line);
        let words: Vec<_> = found
            .iter()
            .filter_map(|line| line.split('\t').next())
            .collect();
        assert_eq!(words, ["--to=revealjs", "docx/[Content_Types].xml"]);
    }
}

fn data_file(name: &str) -> String {
    format!("--print-default-data-file={name}")
}

#[test]
fn a_default_data_file_goes_to_the_output_named_before_it() {
    let directory = Directory::new("data-file");
    let css = include_str!("../../folio-formats/reference/epub.css");
    let css_option = data_file("epub.css");
    assert_eq!(directory.text(&[&css_option, "-o", "a.css"]), css);
    assert!(!directory.0.join("a.css").exists());
    assert_eq!(directory.text(&["-o", "a.css", &css_option]), "");
    assert_eq!(fs::read_to_string(directory.0.join("a.css")).unwrap(), css);
    // Pandoc makes a file of the name `-`, but it means standard output.
    assert_eq!(directory.text(&["-o", "-", &css_option]), css);
    let output = directory.run(&["-o", "new/a.css", &css_option]);
    assert_eq!(output.status.code(), Some(1));
    assert!(!directory.0.join("new").exists());
    // The files of the user do not count.
    fs::create_dir(directory.0.join("data")).unwrap();
    fs::write(directory.0.join("data/epub.css"), "mine").unwrap();
    assert_eq!(directory.text(&["--data-dir=data", &css_option]), css);
    for name in ["nonesuch", "", "../epub.css", "/epub.css", "templates"] {
        let output = directory.run(&[&data_file(name), "--completion=bash"]);
        let message = format!("folioforge: Could not find data file '{name}'\n");
        assert_eq!(failure(&output), (Some(97), message));
    }
}

#[test]
fn templates_among_the_data_files_are_the_default_ones() {
    let directory = Directory::new("data-templates");
    for format in ["latex", "html5", "ms", "typst"] {
        let template = directory.text(&["-D", format]);
        let name = format!("templates/default.{format}");
        assert_eq!(directory.text(&[&data_file(&name)]), template, "{format}");
    }
}

/// The parts of a package, without those that hold the time or only list others.
fn parts(package: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(package)).unwrap();
    let mut parts = Vec::new();
    for index in 0..archive.len() {
        let mut part = archive.by_index(index).unwrap();
        let name = part.name().to_owned();
        let mut bytes = Vec::new();
        part.read_to_end(&mut bytes).unwrap();
        if !["docProps/core.xml", "meta.xml", "META-INF/manifest.xml"].contains(&name.as_str()) {
            parts.push((name, bytes));
        }
    }
    parts.sort();
    parts
}

#[test]
fn a_printed_reference_document_leaves_the_output_as_it_is() {
    let directory = Directory::new("data-reference");
    let text = "% Title\n\n# One\n\nText, `code`{.python} and a note.^[Note]\n\n- item\n\n| a |\n|---|\n| b |\n";
    fs::write(directory.0.join("a.md"), text).unwrap();
    for format in ["docx", "odt", "pptx"] {
        let name = format!("reference.{format}");
        directory.printed(&["-o", &name, &data_file(&name)]);
        let default = directory.printed(&["a.md", "-t", format]);
        let reference = format!("--reference-doc={name}");
        let styled = directory.printed(&["a.md", "-t", format, &reference]);
        assert_eq!(parts(&default), parts(&styled), "{format}");
    }
}
