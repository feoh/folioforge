mod common;

use common::{binary, isolated_command, run_with_stdin, temp_path};
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
const PANDOC_JSON: &[u8] =
    include_bytes!("../../folio-formats/tests/fixtures/pandoc-1.23.1.2-all-constructors.json");
const TEMPLATE_JSON: &[u8] =
    include_bytes!("../../folio-formats/tests/compat/templates/metadata.json");
const MS_FIELD_NOTES_JSON: &[u8] =
    include_bytes!("../../folio-formats/tests/compat/ms/writer/field-notes.json");
const CSL_FIELD_NOTES_JSON: &[u8] =
    include_bytes!("../../folio-formats/tests/compat/csl/writer/field-notes.json");
const CSL_FIELD_NOTES_OUTPUT: &[u8] =
    include_bytes!("../../folio-formats/tests/compat/csl/writer/field-notes.csljson");
const CITEPROC_INPUT: &[u8] =
    include_bytes!("../../folio-formats/tests/fixtures/citeproc-slice.json");
const CITEPROC_AUTHOR_DATE_OUTPUT: &[u8] =
    include_bytes!("../../folio-formats/tests/fixtures/citeproc-author-date.expected.txt");
const CITEPROC_EXTERNAL_OUTPUT: &[u8] = include_bytes!("fixtures/citeproc-external.expected.txt");
const CITEPROC_AUTHOR_DATE_STYLE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../folio-formats/tests/fixtures/citeproc-author-date.csl"
);
const BIB_FIELD_NOTES_JSON: &[u8] =
    include_bytes!("../../folio-formats/tests/compat/bib/writer/field-notes.json");
const BIBTEX_FIELD_NOTES_OUTPUT: &[u8] =
    include_bytes!("../../folio-formats/tests/compat/bib/writer/field-notes.bib");
const BIBLATEX_FIELD_NOTES_OUTPUT: &[u8] =
    include_bytes!("../../folio-formats/tests/compat/bib/writer/field-notes.biblatex");
const MARKDOWN_HTML_SOURCE: &[u8] = include_bytes!("fixtures/markdown-html-roundtrip.md");
const MARKDOWN_HTML_ORACLE: &[u8] =
    include_bytes!("fixtures/pandoc-3.14-markdown-html-roundtrip.json");
const MARKDOWN_HTML_SOURCE_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/markdown-html-roundtrip.md"
);
const RST_EXPANSION_SOURCE_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../folio-formats/tests/compat/rst/reader/expansion/index.rst"
);
const IPYNB_MIME_PRIORITY: &[u8] =
    include_bytes!("../../folio-formats/tests/compat/ipynb/reader/mime-priority.ipynb");

#[test]
fn native_cli_probe_with_empty_home_and_renderer_path_writes_no_files() {
    let root = temp_path("isolated-native-probe");
    fs::create_dir_all(&root).unwrap();
    let output = isolated_command(&root)
        .current_dir(&root)
        .args(["-f", "markdown", "-t", "html"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = output;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"[remote](https://example.invalid/document)\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("https://example.invalid/document"));
    let entries: Vec<_> = fs::read_dir(&root).unwrap().collect();
    assert!(
        entries.is_empty(),
        "native CLI wrote unexpected files: {entries:?}"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn stdin_and_stdout_default_to_markdown_and_html() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    for source in [b"A paragraph.\n".as_slice(), b"# A heading\n".as_slice()] {
        let implicit = run_with_stdin(&[], source, &home);
        let explicit = run_with_stdin(&["-f", "markdown", "-t", "html"], source, &home);
        assert!(
            implicit.status.success(),
            "{}",
            String::from_utf8_lossy(&implicit.stderr)
        );
        assert!(explicit.status.success());
        assert_eq!(implicit.stdout, explicit.stdout);
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn ipynb_best_output_selection_uses_the_requested_writer_target() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let output = run_with_stdin(
        &["-f", "ipynb", "-t", "html", "--ipynb-output=best"],
        IPYNB_MIME_PRIORITY,
        &home,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let rendered = String::from_utf8_lossy(&output.stdout);
    assert!(rendered.contains("<b>one</b>"), "{rendered}");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn rst_explicit_header_anchor_preserves_implicit_section_link_target() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let output = run_with_stdin(
        &["-f", "rst", "-t", "json"],
        b"`Installing the tool`_\n\n.. _anchor:\n\nInstalling the tool\n-------------------\n",
        &home,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(document["blocks"][0]["c"][0]["c"][1][0]["c"], "Installing");
    assert_eq!(
        document["blocks"][0]["c"][0]["c"][2][0],
        "#installing-the-tool"
    );
    assert_eq!(document["blocks"][1]["c"][1][0], "anchor");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn cli_grants_the_input_directory_for_bounded_rst_expansion() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    for (target, expected) in [
        ("markdown", "# Nested Chapter"),
        ("asciidoc", "== Nested Chapter"),
    ] {
        let output = isolated_command(&home)
            .args(["-f", "rst", "-t", target, RST_EXPANSION_SOURCE_PATH])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let output = String::from_utf8(output.stdout).unwrap();
        assert!(output.contains(expected), "{output}");
        assert!(output.contains("Content from the included source file."));
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn shift_heading_level_by_runs_after_reading_and_matches_pandoc_structure() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let source = b"Intro\n\n## Details {#details}\n\n### More\n";
    let output = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            "json",
            "--shift-heading-level-by=-1",
        ],
        source,
        &home,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(document["blocks"][1]["c"][0], 1);
    assert_eq!(document["blocks"][1]["c"][1][0], "details");
    assert_eq!(document["blocks"][2]["c"][0], 2);

    let shifted_below_one = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            "json",
            "--shift-heading-level-by",
            "-2",
        ],
        source,
        &home,
    );
    assert!(shifted_below_one.status.success());
    let document: Value = serde_json::from_slice(&shifted_below_one.stdout).unwrap();
    assert_eq!(document["blocks"][1]["t"], "Para");
    assert_eq!(document["blocks"][2]["c"][0], 1);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn format_extension_overrides_reach_the_reader() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let source = b"\"quoted text\" -- dash\n";
    let enabled = run_with_stdin(&["-f", "markdown+smart", "-t", "json"], source, &home);
    let disabled = run_with_stdin(&["-f", "markdown-smart", "-t", "json"], source, &home);
    assert!(
        enabled.status.success(),
        "{}",
        String::from_utf8_lossy(&enabled.stderr)
    );
    assert!(
        disabled.status.success(),
        "{}",
        String::from_utf8_lossy(&disabled.stderr)
    );

    let enabled: Value = serde_json::from_slice(&enabled.stdout).unwrap();
    let disabled: Value = serde_json::from_slice(&disabled.stdout).unwrap();
    assert_ne!(enabled, disabled);
    assert!(enabled.to_string().contains("Quoted"));
    assert!(!disabled.to_string().contains("Quoted"));
    assert!(disabled.to_string().contains("--"));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn cli_wrap_and_columns_change_text_output() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let source = b"alpha beta gamma delta epsilon\n";
    let automatic = run_with_stdin(
        &["-f", "markdown", "-t", "plain", "--columns=12"],
        source,
        &home,
    );
    let unwrapped = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            "plain",
            "--wrap=none",
            "--columns=12",
        ],
        source,
        &home,
    );
    assert!(
        automatic.status.success(),
        "{}",
        String::from_utf8_lossy(&automatic.stderr)
    );
    assert!(
        unwrapped.status.success(),
        "{}",
        String::from_utf8_lossy(&unwrapped.stderr)
    );
    assert_ne!(automatic.stdout, unwrapped.stdout);
    assert!(String::from_utf8_lossy(&automatic.stdout).lines().count() > 1);
    assert_eq!(
        String::from_utf8_lossy(&unwrapped.stdout).trim(),
        "alpha beta gamma delta epsilon"
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn citeproc_is_opt_in_and_requires_a_local_style() {
    let home = temp_path("citeproc-home");
    fs::create_dir_all(&home).unwrap();
    let plain = run_with_stdin(&["-f", "json", "-t", "plain"], CITEPROC_INPUT, &home);
    assert!(
        plain.status.success(),
        "{}",
        String::from_utf8_lossy(&plain.stderr)
    );
    assert!(String::from_utf8_lossy(&plain.stdout).contains("@alpha"));

    let style_arg = format!("--csl={CITEPROC_AUTHOR_DATE_STYLE}");
    let rendered = run_with_stdin(
        &["-f", "json", "-t", "plain", "--citeproc", &style_arg],
        CITEPROC_INPUT,
        &home,
    );
    assert!(
        rendered.status.success(),
        "{}",
        String::from_utf8_lossy(&rendered.stderr)
    );
    assert_eq!(rendered.stdout, CITEPROC_AUTHOR_DATE_OUTPUT);
    assert!(String::from_utf8_lossy(&rendered.stderr).contains(r#"citation key "missing""#));

    let missing_style = run_with_stdin(
        &["-f", "json", "-t", "plain", "--citeproc"],
        CITEPROC_INPUT,
        &home,
    );
    assert!(!missing_style.status.success());
    assert!(
        String::from_utf8_lossy(&missing_style.stderr)
            .contains("--citeproc and --csl FILE must be used together")
    );
    let bibliography_without_citeproc = run_with_stdin(
        &["-f", "markdown", "-t", "plain", "--bibliography=refs.json"],
        b"text\n",
        &home,
    );
    assert!(!bibliography_without_citeproc.status.success());
    assert!(
        String::from_utf8_lossy(&bibliography_without_citeproc.stderr)
            .contains("--bibliography requires --citeproc and --csl FILE")
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn syntax_highlighting_options_reject_writers_without_native_renderers() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let output = run_with_stdin(
        &["-f", "markdown", "-t", "plain", "--no-highlight"],
        b"text\n",
        &home,
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("options are not supported by the"));
    assert!(output.stdout.is_empty());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn defaults_files_merge_in_order_with_cli_overrides() {
    let home = temp_path("home");
    let config = temp_path("defaults");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("before.txt"), "FIRST INCLUDE\n").unwrap();
    fs::write(config.join("later.txt"), "SECOND INCLUDE\n").unwrap();
    let first = config.join("first.yaml");
    let second = config.join("second.yaml");
    fs::write(
        &first,
        format!(
            "to: plain\nstandalone: true\ncolumns: 50\nmetadata:\n  title: Earlier\ninclude-before-body: [{}]\n",
            config.join("before.txt").display()
        ),
    )
    .unwrap();
    fs::write(
        &second,
        format!(
            "columns: 60\nmetadata:\n  title: Later\ninclude-before-body: [{}]\n",
            config.join("later.txt").display()
        ),
    )
    .unwrap();
    let output = run_with_stdin(
        &[
            "--defaults",
            first.to_str().unwrap(),
            "--defaults",
            second.to_str().unwrap(),
            "--metadata",
            "title=CLI",
            "--columns=20",
            "-f",
            "markdown",
        ],
        b"body text\n",
        &home,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let rendered = String::from_utf8(output.stdout).unwrap();
    assert!(rendered.contains("LaterCLI"), "{rendered}");
    assert!(!rendered.contains("Earlier"), "{rendered}");
    assert!(rendered.contains("FIRST INCLUDE"), "{rendered}");
    assert!(rendered.contains("SECOND INCLUDE"), "{rendered}");
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(config).unwrap();
}

#[test]
fn template_defaults_files_match_pinned_outputs_and_cli_precedence() {
    let home = temp_path("template-defaults-home");
    fs::create_dir_all(&home).unwrap();
    let template_dir = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../folio-formats/tests/compat/templates"
    ));
    let base = isolated_command(&home)
        .current_dir(&template_dir)
        .args([
            "metadata.json",
            "-f",
            "json",
            "-t",
            "plain",
            "--defaults=defaults/base.yaml",
            "--standalone",
        ])
        .output()
        .unwrap();
    assert!(
        base.status.success(),
        "{}",
        String::from_utf8_lossy(&base.stderr)
    );
    assert_eq!(
        base.stdout,
        include_bytes!("../../folio-formats/tests/compat/templates/defaults-only.out")
    );

    let cli_result = isolated_command(&home)
        .current_dir(&template_dir)
        .args([
            "metadata.json",
            "-f",
            "json",
            "-t",
            "plain",
            "--defaults=defaults/base.yaml",
            "--standalone",
            "--template=defaults/cli.template",
            "--data-dir=defaults/data",
            "-V",
            "edition=CLI",
            "-V",
            "lang=fr",
            "-B",
            "defaults/cli-before.txt",
            "-A",
            "defaults/cli-after.txt",
        ])
        .output()
        .unwrap();
    assert!(
        cli_result.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_result.stderr)
    );
    assert_eq!(
        cli_result.stdout,
        include_bytes!("../../folio-formats/tests/compat/templates/defaults-cli-override.out")
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn metadata_files_merge_before_cli_metadata_and_support_defaults_paths() {
    let home = temp_path("home");
    let config = temp_path("metadata-files");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&config).unwrap();
    let metadata = config.join("metadata.yaml");
    let defaults = config.join("defaults.yaml");
    fs::write(
        &metadata,
        "title: External title\nauthor: [First Author, Second Author]\ncustom:\n  reviewed: true\n  count: 3\nrich: A *very* fine [title](https://example.org)\nleading: \"- item\"\nabstract: |\n  First line\n  Second *line*\nempty: null\nempty-string: \"\"\nquoted-multiline: \"First line\\nSecond line\"\n",
    )
    .unwrap();
    fs::write(&defaults, "metadata-files: [metadata.yaml]\n").unwrap();

    let output = run_with_stdin(
        &[
            "--defaults",
            defaults.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "json",
        ],
        b"Body\n",
        &home,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(document["meta"]["title"]["t"], "MetaInlines");
    assert_eq!(document["meta"]["title"]["c"][0]["c"], "External");
    assert_eq!(document["meta"]["author"]["t"], "MetaList");
    assert_eq!(document["meta"]["custom"]["c"]["reviewed"]["c"], true);
    assert_eq!(document["meta"]["custom"]["c"]["count"]["t"], "MetaInlines");
    assert_eq!(document["meta"]["rich"]["c"][2]["t"], "Emph");
    assert_eq!(document["meta"]["rich"]["c"][6]["t"], "Link");
    assert_eq!(document["meta"]["leading"]["t"], "MetaInlines");
    assert_eq!(document["meta"]["abstract"]["t"], "MetaBlocks");
    assert_eq!(document["meta"]["abstract"]["c"][0]["t"], "Para");
    assert_eq!(document["meta"]["empty"]["t"], "MetaString");
    assert_eq!(document["meta"]["empty"]["c"], "");
    assert_eq!(document["meta"]["empty-string"]["t"], "MetaInlines");
    assert_eq!(document["meta"]["quoted-multiline"]["t"], "MetaInlines");
    assert!(document["meta"]["quoted-multiline"]["c"].is_array());

    let cli_override = run_with_stdin(
        &[
            "--metadata-file",
            metadata.to_str().unwrap(),
            "-M",
            "title=CLI",
            "-f",
            "markdown",
            "-t",
            "json",
        ],
        b"Body\n",
        &home,
    );
    assert!(
        cli_override.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_override.stderr)
    );
    let document: Value = serde_json::from_slice(&cli_override.stdout).unwrap();
    assert_eq!(document["meta"]["title"]["t"], "MetaString");
    assert_eq!(document["meta"]["title"]["c"], "CLI");
    assert_eq!(document["meta"]["author"]["t"], "MetaList");

    let title_defaults = config.join("title-defaults.yaml");
    fs::write(&title_defaults, "metadata:\n  title: Defaults title\n").unwrap();
    let defaults_override = run_with_stdin(
        &[
            "--metadata-file",
            metadata.to_str().unwrap(),
            "--defaults",
            title_defaults.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "json",
        ],
        b"Body\n",
        &home,
    );
    assert!(
        defaults_override.status.success(),
        "{}",
        String::from_utf8_lossy(&defaults_override.stderr)
    );
    let document: Value = serde_json::from_slice(&defaults_override.stdout).unwrap();
    assert_eq!(document["meta"]["title"]["c"], "Defaults title");
    assert_eq!(document["meta"]["author"]["t"], "MetaList");

    let defaults_and_cli = run_with_stdin(
        &[
            "--defaults",
            title_defaults.to_str().unwrap(),
            "-M",
            "title=CLI",
            "-f",
            "markdown",
            "-t",
            "json",
        ],
        b"Body\n",
        &home,
    );
    assert!(
        defaults_and_cli.status.success(),
        "{}",
        String::from_utf8_lossy(&defaults_and_cli.stderr)
    );
    let document: Value = serde_json::from_slice(&defaults_and_cli.stdout).unwrap();
    assert_eq!(document["meta"]["title"]["t"], "MetaList");
    assert_eq!(document["meta"]["title"]["c"][0]["c"], "Defaults title");
    assert_eq!(document["meta"]["title"]["c"][1]["c"], "CLI");

    let invalid = config.join("invalid.yaml");
    fs::write(&invalid, "- not a mapping\n").unwrap();
    let invalid_output = run_with_stdin(
        &[
            "--metadata-file",
            invalid.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "json",
        ],
        b"Body\n",
        &home,
    );
    assert_eq!(invalid_output.status.code(), Some(64));
    let invalid_stderr = String::from_utf8_lossy(&invalid_output.stderr);
    assert!(invalid_stderr.contains("(line 1, column 1):"));
    assert!(invalid_stderr.contains("expected YAML object"));
    assert!(!invalid_stderr.contains("Usage:"));
    assert!(invalid_output.stdout.is_empty());

    let complex_key = config.join("complex-map-key.yaml");
    fs::write(&complex_key, "? [a, b]\n: value\n").unwrap();
    let complex_key_output = run_with_stdin(
        &[
            "--metadata-file",
            complex_key.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "json",
        ],
        b"Body\n",
        &home,
    );
    assert_eq!(complex_key_output.status.code(), Some(64));
    let complex_key_stderr = String::from_utf8_lossy(&complex_key_output.stderr);
    assert!(complex_key_stderr.contains("expected a scalar key, but got a list"));
    assert!(complex_key_stderr.contains("line 1, column 1"));
    assert!(!complex_key_stderr.contains("Usage:"));
    assert!(complex_key_output.stdout.is_empty());

    let malformed = config.join("malformed.yaml");
    fs::write(&malformed, "title: [unterminated\n").unwrap();
    let malformed_output = run_with_stdin(
        &[
            "--metadata-file",
            malformed.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "json",
        ],
        b"Body\n",
        &home,
    );
    assert!(!malformed_output.status.success());
    assert!(String::from_utf8_lossy(&malformed_output.stderr).contains("invalid metadata file"));
    assert!(malformed_output.stdout.is_empty());

    let tagged = config.join("tagged.yaml");
    fs::write(&tagged, "value: !custom payload\n").unwrap();
    let tagged_output = run_with_stdin(
        &[
            "--metadata-file",
            tagged.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "json",
        ],
        b"Body\n",
        &home,
    );
    assert!(!tagged_output.status.success());
    assert!(
        String::from_utf8_lossy(&tagged_output.stderr)
            .contains("tagged YAML values are not supported")
    );
    assert!(tagged_output.stdout.is_empty());

    let nested = config.join("nested.yaml");
    let mut nested_source = String::from("root:\n");
    for depth in 1..=10 {
        nested_source.push_str(&"  ".repeat(depth));
        nested_source.push_str(if depth == 10 {
            "leaf: value\n"
        } else {
            "child:\n"
        });
    }
    fs::write(&nested, nested_source).unwrap();
    let nested_output = run_with_stdin(
        &[
            "--metadata-file",
            nested.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "json",
        ],
        b"Body\n",
        &home,
    );
    assert!(!nested_output.status.success());
    assert!(String::from_utf8_lossy(&nested_output.stderr).contains("nesting exceeds 8 levels"));
    assert!(nested_output.stdout.is_empty());

    let oversized = config.join("oversized.yaml");
    fs::write(&oversized, vec![b'a'; 1024 * 1024 + 1]).unwrap();
    let oversized_output = run_with_stdin(
        &[
            "--metadata-file",
            oversized.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "json",
        ],
        b"Body\n",
        &home,
    );
    assert!(!oversized_output.status.success());
    assert!(
        String::from_utf8_lossy(&oversized_output.stderr).contains("byte limit"),
        "{}",
        String::from_utf8_lossy(&oversized_output.stderr)
    );
    assert!(oversized_output.stdout.is_empty());

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = temp_path("metadata-outside");
        fs::write(&outside, "secret: value\n").unwrap();
        let link = config.join("outside.yaml");
        symlink(&outside, &link).unwrap();
        let denied_output = run_with_stdin(
            &[
                "--metadata-file",
                link.to_str().unwrap(),
                "-f",
                "markdown",
                "-t",
                "json",
            ],
            b"Body\n",
            &home,
        );
        assert!(!denied_output.status.success());
        assert!(
            String::from_utf8_lossy(&denied_output.stderr)
                .contains("outside explicitly allowed roots")
        );
        assert!(denied_output.stdout.is_empty());
        fs::remove_file(link).unwrap();
        fs::remove_file(outside).unwrap();
    }

    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(config).unwrap();
}

#[test]
fn tab_defaults_and_cli_overrides_match_pandoc_314() {
    // Pandoc 3.14 lets explicit true and false CLI values override defaults-file values.
    let home = temp_path("home");
    let config = temp_path("tab-defaults");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&config).unwrap();
    let first = config.join("first.yaml");
    let second = config.join("second.yaml");
    let parent = config.join("parent.yaml");
    fs::write(
        &parent,
        "defaults: first.yaml\npreserve-tabs: false\ntab-stop: 2\n",
    )
    .unwrap();
    fs::write(
        &first,
        "from: markdown\nto: json\ntab-stop: 8\npreserve-tabs: true\n",
    )
    .unwrap();
    fs::write(&second, "preserve-tabs: false\n").unwrap();
    let input = b"```\na\tb\n```\n";
    for (args, expected) in [
        (vec!["--defaults", first.to_str().unwrap()], "a\tb"),
        (vec!["--defaults", parent.to_str().unwrap()], "a b"),
        (
            vec!["--defaults", first.to_str().unwrap(), "--tab-stop=2"],
            "a\tb",
        ),
        (
            vec![
                "--defaults",
                first.to_str().unwrap(),
                "--preserve-tabs=false",
            ],
            "a       b",
        ),
        (
            vec![
                "--defaults",
                first.to_str().unwrap(),
                "--preserve-tabs=false",
                "--tab-stop=4",
            ],
            "a   b",
        ),
        (
            vec![
                "--defaults",
                parent.to_str().unwrap(),
                "--preserve-tabs=true",
            ],
            "a\tb",
        ),
        (
            vec!["--defaults", first.to_str().unwrap(), "-pfalse"],
            "a       b",
        ),
        (
            vec![
                "--defaults",
                first.to_str().unwrap(),
                "--defaults",
                second.to_str().unwrap(),
            ],
            "a       b",
        ),
        (
            vec![
                "--defaults",
                first.to_str().unwrap(),
                "--defaults",
                second.to_str().unwrap(),
                "--tab-stop=2",
            ],
            "a b",
        ),
        (
            vec![
                "--defaults",
                first.to_str().unwrap(),
                "--defaults",
                second.to_str().unwrap(),
                "--preserve-tabs",
            ],
            "a\tb",
        ),
    ] {
        let output = run_with_stdin(&args, input, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["c"][1], expected);
    }
    for (option, accepted) in [
        ("--preserve-tabs=true", true),
        ("--preserve-tabs=maybe", false),
    ] {
        let output = run_with_stdin(
            &[
                "--defaults",
                first.to_str().unwrap(),
                option,
                "-f",
                "markdown",
                "-t",
                "json",
            ],
            input,
            &home,
        );
        assert_eq!(output.status.success(), accepted);
        if !accepted {
            assert!(String::from_utf8_lossy(&output.stderr).contains("true or false"));
        }
    }
    for (content, accepted) in [
        ("tab-stop: 8\n", true),
        ("preserve-tabs: true\n", true),
        ("preserve-tabs: false\n", true),
    ] {
        fs::write(&second, content).unwrap();
        let output = run_with_stdin(
            &[
                "--defaults",
                second.to_str().unwrap(),
                "-f",
                "rst",
                "-t",
                "json",
            ],
            b"hello\n",
            &home,
        );
        assert_eq!(
            output.status.success(),
            accepted,
            "{content}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    for content in ["tab-stop: 0\n", "tab-stop: nope\n", "preserve-tabs: nope\n"] {
        fs::write(&second, content).unwrap();
        let output = run_with_stdin(&["--defaults", second.to_str().unwrap()], input, &home);
        assert!(!output.status.success(), "accepted {content:?}");
        assert!(output.stdout.is_empty());
    }
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(config).unwrap();
}

#[test]
fn explicit_cli_format_overrides_defaults_file_format() {
    let home = temp_path("home");
    let config = temp_path("format-defaults");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&config).unwrap();
    let defaults = config.join("defaults.yaml");
    fs::write(&defaults, "to: plain\n").unwrap();

    let output = run_with_stdin(
        &[
            "--defaults",
            defaults.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "html",
        ],
        b"body text\n",
        &home,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "<p>body text</p>\n"
    );
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(config).unwrap();
}

#[test]
fn defaults_resource_paths_resolve_relative_to_the_defaults_file() {
    let home = temp_path("home");
    let config = temp_path("resource-defaults");
    let input_dir = temp_path("resource-input");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(config.join("resources")).unwrap();
    fs::create_dir_all(&input_dir).unwrap();
    let input = input_dir.join("source.md");
    let output = input_dir.join("result.rtf");
    fs::write(&input, "![small](tiny.png)\n").unwrap();
    let mut png = vec![0_u8; 24];
    png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    png[16..20].copy_from_slice(&2_u32.to_be_bytes());
    png[20..24].copy_from_slice(&3_u32.to_be_bytes());
    fs::write(config.join("resources/tiny.png"), png).unwrap();
    let defaults = config.join("defaults.yaml");
    fs::write(&defaults, "resource-path: [resources]\n").unwrap();

    let result = isolated_command(&home)
        .args([
            "--defaults",
            defaults.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "rtf",
            "-o",
            output.to_str().unwrap(),
        ])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let rendered = fs::read_to_string(&output).unwrap();
    assert!(
        rendered.contains("{\\pict\\pngblip 89504e470d0a1a0a"),
        "{rendered}"
    );
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(config).unwrap();
    fs::remove_dir_all(input_dir).unwrap();
}

#[test]
fn malformed_and_cyclic_defaults_fail_before_creating_output() {
    let home = temp_path("home");
    let config = temp_path("bad-defaults");
    let output_path = temp_path("output.html");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&config).unwrap();
    let malformed = config.join("malformed.yaml");
    fs::write(&malformed, "to: [broken\n").unwrap();
    let cyclic = config.join("cycle.yaml");
    fs::write(&cyclic, "defaults: [cycle.yaml]\n").unwrap();
    let unsupported = config.join("unsupported.yaml");
    fs::write(&unsupported, "filters: [filter.lua]\n").unwrap();
    let unsupported_lang = config.join("unsupported-lang.yaml");
    fs::write(&unsupported_lang, "lang: en\n").unwrap();

    for defaults in [&malformed, &cyclic, &unsupported, &unsupported_lang] {
        let result = run_with_stdin(
            &[
                "--defaults",
                defaults.to_str().unwrap(),
                "-f",
                "markdown",
                "-t",
                "html",
                "-o",
                output_path.to_str().unwrap(),
            ],
            b"body\n",
            &home,
        );
        assert!(!result.status.success());
        assert!(!output_path.exists());
        let stderr = String::from_utf8_lossy(&result.stderr);
        if defaults.as_path() == unsupported.as_path() {
            assert!(
                stderr.contains("unsupported defaults key \"filters\""),
                "unsupported defaults key diagnostic was not specific: {stderr}"
            );
        }
        if defaults.as_path() == unsupported_lang.as_path() {
            assert!(
                stderr.contains("unsupported defaults key \"lang\""),
                "unsupported defaults language diagnostic was not specific: {stderr}"
            );
        }
    }
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(config).unwrap();
}

#[test]
fn resource_path_grants_offline_media_lookup_to_the_writer() {
    let home = temp_path("home");
    let input_dir = temp_path("input");
    let resources = temp_path("resources");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&input_dir).unwrap();
    fs::create_dir_all(&resources).unwrap();
    let input = input_dir.join("source.md");
    let image = resources.join("tiny.png");
    let output = input_dir.join("result.rtf");
    fs::write(&input, "![small](tiny.png)\n").unwrap();
    let mut png = vec![0_u8; 24];
    png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    png[16..20].copy_from_slice(&2_u32.to_be_bytes());
    png[20..24].copy_from_slice(&3_u32.to_be_bytes());
    fs::write(image, png).unwrap();

    let result = isolated_command(&home)
        .args([
            "--resource-path",
            resources.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "rtf",
            "-o",
            output.to_str().unwrap(),
        ])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let rendered = fs::read_to_string(&output).unwrap();
    assert!(
        rendered.contains("{\\pict\\pngblip 89504e470d0a1a0a"),
        "{rendered}"
    );
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(input_dir).unwrap();
    fs::remove_dir_all(resources).unwrap();
}

#[test]
fn extract_media_stages_files_and_rewrites_image_paths_and_self_contained_embeds() {
    let home = temp_path("home");
    let input_dir = temp_path("input");
    let extracted = PathBuf::from("unicode-media");
    let extracted_dir = input_dir.join(&extracted);
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&input_dir).unwrap();
    let input = input_dir.join("source.md");
    let image = input_dir.join("tiny.png");
    let output = input_dir.join("result.html");
    let bytes = b"media bytes";
    let unicode_path = input_dir.join("café.png");
    let unicode_bytes = b"unicode media bytes";
    fs::write(
        &input,
        "![small](tiny.png) ![again](tiny.png)\n![unicode](café.png) ![unicode again](café.png)\n",
    )
    .unwrap();
    fs::write(&image, bytes).unwrap();
    fs::write(&unicode_path, unicode_bytes).unwrap();

    let result = isolated_command(&home)
        .current_dir(&input_dir)
        .args([
            "--extract-media",
            extracted.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "html",
            "-o",
        ])
        .arg(&output)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let rendered = fs::read_to_string(&output).unwrap();
    assert!(rendered.contains("unicode-media/tiny.png"), "{rendered}");
    assert_eq!(rendered.matches("unicode-media/tiny.png").count(), 2);
    assert_eq!(rendered.matches("unicode-media/café.png").count(), 2);
    assert_eq!(fs::read(extracted_dir.join("tiny.png")).unwrap(), bytes);
    assert_eq!(
        fs::read(extracted_dir.join("café.png")).unwrap(),
        unicode_bytes
    );

    let embedded = isolated_command(&home)
        .args(["--self-contained", "-f", "markdown", "-t", "html"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        embedded.status.success(),
        "{}",
        String::from_utf8_lossy(&embedded.stderr)
    );
    let rendered = String::from_utf8_lossy(&embedded.stdout);
    assert!(
        rendered.contains("<html"),
        "--self-contained did not enable standalone output: {rendered}"
    );
    assert!(String::from_utf8_lossy(&embedded.stderr).contains("Deprecated: --self-contained"));
    assert!(rendered.contains("data:image/png;base64,"), "{rendered}");
    assert!(
        rendered.matches("data:image/png;base64,").count() >= 2,
        "{rendered}"
    );
    assert!(!rendered.contains("tiny.png"), "{rendered}");

    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(input_dir).unwrap();
}

#[test]
fn missing_media_matches_pandoc_warning_and_fallback_behavior() {
    let home = temp_path("home");
    let input_dir = temp_path("input");
    let extracted = temp_path("media");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&input_dir).unwrap();
    let input = input_dir.join("missing.md");
    fs::write(&input, "![missing](does-not-exist.png)\n").unwrap();

    let extraction = isolated_command(&home)
        .args([
            "--extract-media",
            extracted.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "html",
        ])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        extraction.status.success(),
        "{}",
        String::from_utf8_lossy(&extraction.stderr)
    );
    assert!(
        String::from_utf8_lossy(&extraction.stderr)
            .contains("Could not fetch resource does-not-exist.png")
    );
    let extracted_html = String::from_utf8_lossy(&extraction.stdout);
    assert!(extracted_html.contains("<figure>"), "{extracted_html}");
    assert!(
        extracted_html.contains("image placeholder"),
        "{extracted_html}"
    );
    assert!(
        extracted_html.contains("data-original-image-src=\"does-not-exist.png\""),
        "{extracted_html}"
    );
    assert!(!extracted.exists());

    let embedding = isolated_command(&home)
        .args(["--embed-resources", "-f", "markdown", "-t", "html"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        embedding.status.success(),
        "{}",
        String::from_utf8_lossy(&embedding.stderr)
    );
    assert!(
        String::from_utf8_lossy(&embedding.stderr)
            .contains("Could not fetch resource does-not-exist.png")
    );
    assert!(String::from_utf8_lossy(&embedding.stdout).contains("<img src=\"does-not-exist.png\""));

    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(input_dir).unwrap();
}

#[test]
fn existing_extraction_destination_is_preserved_on_failure() {
    let home = temp_path("home");
    let input_dir = temp_path("input");
    let extracted = temp_path("existing-media");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&input_dir).unwrap();
    fs::create_dir_all(&extracted).unwrap();
    let input = input_dir.join("source.md");
    let output = input_dir.join("result.html");
    fs::write(&input, "![small](tiny.png)\n").unwrap();
    fs::write(input_dir.join("tiny.png"), b"media bytes").unwrap();
    let sentinel = extracted.join("sentinel.txt");
    fs::write(&sentinel, b"keep this directory intact").unwrap();
    fs::write(&output, b"preserve existing output").unwrap();

    let result = isolated_command(&home)
        .args([
            "--extract-media",
            extracted.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "html",
            "-o",
        ])
        .arg(&output)
        .arg(&input)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(fs::read(&sentinel).unwrap(), b"keep this directory intact");
    assert_eq!(fs::read(&output).unwrap(), b"preserve existing output");

    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(input_dir).unwrap();
    fs::remove_dir_all(extracted).unwrap();
}

#[test]
fn stdout_stays_empty_when_extraction_destination_already_exists() {
    let home = temp_path("home");
    let input_dir = temp_path("input");
    let extracted = temp_path("existing-media");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&input_dir).unwrap();
    fs::create_dir_all(&extracted).unwrap();
    let input = input_dir.join("source.md");
    let sentinel = extracted.join("sentinel.txt");
    fs::write(&input, "![small](tiny.png)\n").unwrap();
    fs::write(input_dir.join("tiny.png"), b"media bytes").unwrap();
    fs::write(&sentinel, b"keep this directory intact").unwrap();

    let result = isolated_command(&home)
        .args([
            "--extract-media",
            extracted.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "html",
            "-o",
            "-",
        ])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert_eq!(fs::read(&sentinel).unwrap(), b"keep this directory intact");

    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(input_dir).unwrap();
    fs::remove_dir_all(extracted).unwrap();
}

#[cfg(unix)]
#[test]
fn dangling_extraction_symlink_is_not_treated_as_an_absent_destination() {
    use std::os::unix::fs::symlink;

    let home = temp_path("home");
    let input_dir = temp_path("input");
    let extracted = temp_path("dangling-media-link");
    let output = temp_path("output.html");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&input_dir).unwrap();
    let input = input_dir.join("source.md");
    fs::write(&input, "![small](tiny.png)\n").unwrap();
    fs::write(input_dir.join("tiny.png"), b"media bytes").unwrap();
    symlink(temp_path("missing-media-target"), &extracted).unwrap();

    let result = isolated_command(&home)
        .args([
            "--extract-media",
            extracted.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "html",
            "-o",
        ])
        .arg(&output)
        .arg(&input)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(
        fs::symlink_metadata(&extracted)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(!output.exists());

    fs::remove_file(extracted).unwrap();
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(input_dir).unwrap();
}

#[test]
fn extraction_rolls_back_media_when_atomic_output_installation_fails() {
    let home = temp_path("home");
    let input_dir = temp_path("input");
    let extracted = temp_path("media");
    let missing_output_dir = temp_path("missing-output-dir");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&input_dir).unwrap();
    let input = input_dir.join("source.md");
    fs::write(&input, "![small](tiny.png)\n").unwrap();
    fs::write(input_dir.join("tiny.png"), b"media bytes").unwrap();

    let result = isolated_command(&home)
        .args([
            "--extract-media",
            extracted.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "html",
            "-o",
        ])
        .arg(missing_output_dir.join("result.html"))
        .arg(&input)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(!extracted.exists(), "extracted media was not rolled back");

    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(input_dir).unwrap();
}

#[test]
fn extraction_rejects_distinct_assets_with_the_same_logical_name() {
    let home = temp_path("home");
    let input_dir = temp_path("input");
    let resources = temp_path("resources");
    let extracted = temp_path("media");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&input_dir).unwrap();
    fs::create_dir_all(&resources).unwrap();
    let input = input_dir.join("source.md");
    let first = input_dir.join("same.png");
    let second = resources.join("same.png");
    fs::write(&first, b"first asset").unwrap();
    fs::write(&second, b"second asset").unwrap();
    fs::write(
        &input,
        format!(
            "![first]({}) ![second]({})\n",
            first.display(),
            second.display()
        ),
    )
    .unwrap();

    let result = isolated_command(&home)
        .args([
            "--resource-path",
            resources.to_str().unwrap(),
            "--extract-media",
            extracted.to_str().unwrap(),
            "-f",
            "markdown",
            "-t",
            "html",
        ])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("media extraction name collision"));
    assert!(!extracted.exists());

    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(input_dir).unwrap();
    fs::remove_dir_all(resources).unwrap();
}

#[test]
fn citeproc_loads_bounded_external_bibliographies_in_pandoc_order() {
    let home = temp_path("citeproc-bibliography-home");
    let dir = temp_path("citeproc-bibliography");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&dir).unwrap();
    let input = dir.join("input.md");
    let first = dir.join("first.json");
    let second = dir.join("second.yaml");
    let metadata_input = dir.join("metadata.json");
    fs::write(&input, "[@alpha; @beta; @alpha]\n\n[@missing]\n").unwrap();
    fs::write(&metadata_input, CITEPROC_INPUT).unwrap();
    fs::write(
        &first,
        include_bytes!("fixtures/citeproc-external-first.json"),
    )
    .unwrap();
    fs::write(
        &second,
        include_bytes!("fixtures/citeproc-external-last.yaml"),
    )
    .unwrap();
    let first_arg = format!("--bibliography={}", first.display());
    let second_arg = format!("--bibliography={}", second.display());
    let style_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/citeproc-external.csl"
    );
    let style_arg = format!("--csl={style_path}");
    let output = isolated_command(&home)
        .args([
            "-f",
            "markdown",
            "-t",
            "plain",
            "--citeproc",
            &style_arg,
            &first_arg,
            &second_arg,
        ])
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, CITEPROC_EXTERNAL_OUTPUT);
    assert!(String::from_utf8_lossy(&output.stderr).contains(r#"citation key "missing""#));

    let style_arg = format!("--csl={CITEPROC_AUTHOR_DATE_STYLE}");
    let metadata_priority = isolated_command(&home)
        .args([
            "-f",
            "json",
            "-t",
            "plain",
            "--citeproc",
            &style_arg,
            &first_arg,
            &second_arg,
        ])
        .arg(&metadata_input)
        .output()
        .unwrap();
    assert!(
        metadata_priority.status.success(),
        "{}",
        String::from_utf8_lossy(&metadata_priority.stderr)
    );
    assert_eq!(metadata_priority.stdout, CITEPROC_AUTHOR_DATE_OUTPUT);

    let missing_arg = format!("--bibliography={}", dir.join("missing.json").display());
    let missing = isolated_command(&home)
        .args([
            "-f",
            "markdown",
            "-t",
            "plain",
            "--citeproc",
            &style_arg,
            &missing_arg,
        ])
        .arg(&input)
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("bibliography"));
    assert!(missing.stdout.is_empty());
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn markdown_tab_stop_and_preserve_tabs_match_pandoc_314() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let input = b"```\na\tb\n12345\tz\n```\n";
    // Oracle: Pandoc 3.14 -f markdown -t json with the same input and flags.
    for (options, expected) in [
        (vec![], "a   b\n12345   z"),
        (vec!["--tab-stop=4"], "a   b\n12345   z"),
        (vec!["--tab-stop", "8"], "a       b\n12345   z"),
        (vec!["--preserve-tabs", "--tab-stop=8"], "a\tb\n12345\tz"),
        (vec!["--tab-stop=8", "--preserve-tabs"], "a\tb\n12345\tz"),
        (vec!["--tab-stop=2", "--tab-stop=8"], "a       b\n12345   z"),
    ] {
        let mut args = vec!["-f", "markdown", "-t", "json"];
        args.extend(options);
        let output = run_with_stdin(&args, input, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["c"][1], expected);
    }
    for option in ["--tab-stop=0", "--tab-stop=-1", "--tab-stop=not-a-number"] {
        let invalid = run_with_stdin(&["-f", "markdown", option], input, &home);
        assert!(!invalid.status.success());
        assert!(String::from_utf8_lossy(&invalid.stderr).contains("greater than 0"));
    }
    for (option, expected) in [("--tab-stop=8", "a       b"), ("--preserve-tabs", "a\tb")] {
        let output = run_with_stdin(
            &["-f", "markdown", "-t", "json", option],
            b"```\na\r\tb\n```\n",
            &home,
        );
        assert!(output.status.success());
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["c"][1], expected);
    }
    for profile in [
        "markdown",
        "markdown_strict",
        "markdown_mmd",
        "markdown_phpextra",
        "markdown_github",
    ] {
        let output = run_with_stdin(&["-f", profile, "-t", "json"], b"    a\tb\n", &home);
        assert!(
            output.status.success(),
            "{profile}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["c"][1], "a   b", "{profile}");
    }
    let default_cr = run_with_stdin(
        &["-f", "markdown", "-t", "json"],
        b"```\na\r\tb\n```\n",
        &home,
    );
    assert!(default_cr.status.success());
    let document: Value = serde_json::from_slice(&default_cr.stdout).unwrap();
    assert_eq!(document["blocks"][0]["c"][1], "a   b");
    let unicode = run_with_stdin(
        &["-f", "markdown", "-t", "json", "--tab-stop=8"],
        "```\nÉ\tb\n```\n".as_bytes(),
        &home,
    );
    assert!(unicode.status.success());
    let document: Value = serde_json::from_slice(&unicode.stdout).unwrap();
    assert_eq!(document["blocks"][0]["c"][1], "É       b");
    let oversized = run_with_stdin(&["-f", "markdown", "--tab-stop=134217729"], input, &home);
    assert!(!oversized.status.success());
    assert!(String::from_utf8_lossy(&oversized.stderr).contains("byte limit"));
    let invalid_width = run_with_stdin(&["-f", "markdown", "--tab-stop=0"], input, &home);
    assert!(!invalid_width.status.success());
    assert!(
        String::from_utf8_lossy(&invalid_width.stderr).contains("must be a number greater than 0")
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn latex_verbatim_tab_options_match_pandoc_314() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let input = "\\begin{verbatim}\nÉ\tbeta\n12345\tz\n\\end{verbatim}\n";
    for (options, expected) in [
        (vec![], "É   beta\n12345   z"),
        (vec!["--tab-stop=2"], "É beta\n12345 z"),
        (vec!["--tab-stop=8"], "É       beta\n12345   z"),
        (vec!["--preserve-tabs"], "É\tbeta\n12345\tz"),
        (
            vec!["--preserve-tabs=false", "--tab-stop=2"],
            "É beta\n12345 z",
        ),
    ] {
        let mut args = vec!["-f", "latex", "-t", "json"];
        args.extend(options);
        let output = run_with_stdin(&args, input.as_bytes(), &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["c"][1], expected);
    }
    let invalid = run_with_stdin(
        &["-f", "latex", "-t", "json", "--tab-stop=0"],
        input.as_bytes(),
        &home,
    );
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("greater than 0"));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn mediawiki_tab_options_match_pandoc_314() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let input = b"\talpha\tbeta\n";
    for (options, expected) in [
        (
            vec![],
            serde_json::json!([{"t":"Para","c":[{"t":"Code","c":[["",[],[]],"   alpha   beta"]}]}]),
        ),
        (
            vec!["--tab-stop=2"],
            serde_json::json!([{"t":"Para","c":[{"t":"Code","c":[["",[],[]]," alpha beta"]}]}]),
        ),
        (
            vec!["--tab-stop=8"],
            serde_json::json!([{"t":"Para","c":[{"t":"Code","c":[["",[],[]],"       alpha   beta"]}]}]),
        ),
        (
            vec!["--preserve-tabs", "--tab-stop=8"],
            serde_json::json!([{"t":"Para","c":[{"t":"Str","c":"alpha"},{"t":"Space"},{"t":"Str","c":"beta"}]}]),
        ),
        (
            vec!["--preserve-tabs=false", "--tab-stop=8"],
            serde_json::json!([{"t":"Para","c":[{"t":"Code","c":[["",[],[]],"       alpha   beta"]}]}]),
        ),
    ] {
        let mut args = vec!["-f", "mediawiki", "-t", "json"];
        args.extend(options);
        let output = run_with_stdin(&args, input, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"], expected);
    }
    let boundary = run_with_stdin(
        &["-f", "mediawiki", "-t", "json", "--tab-stop=8"],
        "\u{feff}É\r\tbeta\r\n".as_bytes(),
        &home,
    );
    assert!(boundary.status.success());
    let document: Value = serde_json::from_slice(&boundary.stdout).unwrap();
    assert_eq!(
        document["blocks"],
        serde_json::json!([{"t":"Para","c":[{"t":"Str","c":"É"},{"t":"Space"},{"t":"Str","c":"beta"}]}])
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn dokuwiki_tab_options_match_pandoc_314() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let input = b"\talpha\tbeta\n";
    for (options, expected) in [
        (
            vec![],
            serde_json::json!([{"t":"CodeBlock","c":[["",[],[]],"  alpha   beta\n"]}]),
        ),
        (
            vec!["--tab-stop=2"],
            serde_json::json!([{"t":"CodeBlock","c":[["",[],[]],"alpha beta\n"]}]),
        ),
        (
            vec!["--tab-stop=8"],
            serde_json::json!([{"t":"CodeBlock","c":[["",[],[]],"      alpha   beta\n"]}]),
        ),
        (
            vec!["--preserve-tabs"],
            serde_json::json!([{"t":"Para","c":[{"t":"Str","c":"alpha"},{"t":"Space"},{"t":"Str","c":"beta"}]}]),
        ),
    ] {
        let mut args = vec!["-f", "dokuwiki", "-t", "json"];
        args.extend(options);
        let output = run_with_stdin(&args, input, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"], expected);
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn asciidoc_cli_preserves_leading_tabs_for_reader_specific_semantics() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    for (input, options, expected) in [
        (
            b"\tX\n".as_slice(),
            vec![],
            serde_json::json!([{"t":"CodeBlock","c":[["",[],[]],"X\n"]}]),
        ),
        (
            b"\tX\n".as_slice(),
            vec!["--preserve-tabs"],
            serde_json::json!([{"t":"Para","c":[{"t":"Str","c":"X"}]}]),
        ),
        (
            b"A\n\tX\nB\n".as_slice(),
            vec![],
            serde_json::json!([{"t":"Para","c":[{"t":"Str","c":"A"},{"t":"SoftBreak"},{"t":"Str","c":"X"},{"t":"SoftBreak"},{"t":"Str","c":"B"}]}]),
        ),
        (
            b"A\n\n\tX\n".as_slice(),
            vec!["--tab-stop=8"],
            serde_json::json!([
                {"t":"Para","c":[{"t":"Str","c":"A"}]},
                {"t":"CodeBlock","c":[["",[],[]],"X\n"]}
            ]),
        ),
    ] {
        let mut args = vec!["-f", "asciidoc", "-t", "json"];
        args.extend(options);
        let output = run_with_stdin(&args, input, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"], expected);
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn jira_tab_options_match_pandoc_314() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    for (options, expected) in [
        (
            vec!["--tab-stop=2"],
            serde_json::json!([{"t":"CodeBlock","c":[["",["java"],[]],"  X\n"]}]),
        ),
        (
            vec!["--tab-stop=8"],
            serde_json::json!([{"t":"CodeBlock","c":[["",["java"],[]],"        X\n"]}]),
        ),
        (
            vec!["--preserve-tabs"],
            serde_json::json!([{"t":"CodeBlock","c":[["",["java"],[]],"\tX\n"]}]),
        ),
    ] {
        let mut args = vec!["-f", "jira", "-t", "json"];
        args.extend(options);
        let output = run_with_stdin(&args, b"{code}\n\tX\n{code}\n", &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"], expected);
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn commonmark_tab_options_match_pandoc_314() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    for profile in ["commonmark", "commonmark_x", "gfm"] {
        for input in [
            b"```\na\r\tb\n```\n".as_slice(),
            "\u{feff}```\na\tb\n```\n".as_bytes(),
        ] {
            let default = run_with_stdin(&["-f", profile, "-t", "json"], input, &home);
            let explicit =
                run_with_stdin(&["-f", profile, "-t", "json", "--tab-stop=4"], input, &home);
            assert!(default.status.success());
            assert!(explicit.status.success());
            assert_eq!(default.stdout, explicit.stdout, "{profile}");
        }
        for (option, expected) in [
            ("--tab-stop=4", "a   b\n12345   z"),
            ("--tab-stop=8", "a       b\n12345   z"),
            ("--preserve-tabs", "a\tb\n12345\tz"),
        ] {
            let output = run_with_stdin(
                &["-f", profile, "-t", "json", option],
                b"```\na\tb\n12345\tz\n```\n",
                &home,
            );
            assert!(
                output.status.success(),
                "{profile} {option}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let document: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(
                document["blocks"][0]["c"][1], expected,
                "{profile} {option}"
            );
        }
    }
    let yaml_input = b"---\ntitle: \"a\tb\"\n---\n\nBody\n";
    let default = run_with_stdin(&["-f", "commonmark_x", "-t", "json"], yaml_input, &home);
    let explicit = run_with_stdin(
        &["-f", "commonmark_x", "-t", "json", "--tab-stop=4"],
        yaml_input,
        &home,
    );
    assert!(default.status.success());
    assert!(explicit.status.success());
    assert_eq!(default.stdout, explicit.stdout);
    let defaults = home.join("tabs.yaml");
    fs::write(&defaults, "from: commonmark_x\nto: json\ntab-stop: 8\n").unwrap();
    for (extra, expected) in [(vec![], "a       b"), (vec!["--preserve-tabs"], "a\tb")] {
        let mut args = vec!["--defaults", defaults.to_str().unwrap()];
        args.extend(extra);
        let output = run_with_stdin(&args, b"```\na\tb\n```\n", &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["c"][1], expected);
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn commonmark_default_tab_expansion_obeys_input_limit() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    // Four spaces per tab exceed the 128 MiB expansion limit by one stop.
    let input = vec![b'\t'; (128 * 1024 * 1024 / 4) + 1];
    let output = run_with_stdin(&["-f", "commonmark", "-t", "json"], &input, &home);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("byte limit"));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn asciidoc_tab_options_match_pandoc_314() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let input = b"----\na\tb\n12345\tz\n----\n";
    for (args, expected) in [
        (vec![], "a   b\n12345   z"),
        (vec!["--tab-stop=8"], "a       b\n12345   z"),
        (vec!["--preserve-tabs"], "a\tb\n12345\tz"),
    ] {
        let mut command = vec!["-f", "asciidoc", "-t", "json"];
        command.extend(args);
        let output = run_with_stdin(&command, input, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["c"][1], expected);
    }
    for invalid in [b"\xff".as_slice(), b"\xff\t".as_slice()] {
        let output = run_with_stdin(&["-f", "asciidoc", "-t", "json"], invalid, &home);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("asciidoc"));
    }
    let too_large = vec![b'\r'; folio_formats::asciidoc::MAX_SOURCE_BYTES + 1];
    let output = run_with_stdin(&["-f", "asciidoc", "-t", "json"], &too_large, &home);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("1 MiB"));
    let output = run_with_stdin(
        &["-f", "asciidoc", "-t", "json", "--tab-stop=1048577"],
        b"----\n\tX\n----\n",
        &home,
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("1 MiB"));
    let defaults = home.join("tabs.yaml");
    fs::write(&defaults, "from: asciidoc\nto: json\ntab-stop: 8\n").unwrap();
    for (extra, expected) in [(vec![], "a       b"), (vec!["--preserve-tabs"], "a\tb")] {
        let mut args = vec!["--defaults", defaults.to_str().unwrap()];
        args.extend(extra);
        let output = run_with_stdin(&args, b"----\na\tb\n----\n", &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["c"][1], expected);
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn tabbed_text_ignores_leading_utf8_bom() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    for (format, extra, input) in [
        ("markdown", vec![], "\tX\n"),
        ("commonmark", vec![], "\tX\n"),
        ("commonmark", vec!["--preserve-tabs"], "\tX\n"),
        ("commonmark", vec!["--tab-stop=8"], "\tX\n"),
        ("asciidoc", vec!["--tab-stop=8"], "----\na\tb\n----\n"),
        ("markdown", vec![], "plain text\n"),
    ] {
        let mut args = vec!["-f", format, "-t", "json"];
        args.extend(extra);
        let plain = run_with_stdin(&args, input.as_bytes(), &home);
        let with_bom = run_with_stdin(&args, format!("\u{feff}{input}").as_bytes(), &home);
        assert!(plain.status.success());
        assert!(
            with_bom.status.success(),
            "{}",
            String::from_utf8_lossy(&with_bom.stderr)
        );
        let plain: Value = serde_json::from_slice(&plain.stdout).unwrap();
        let with_bom: Value = serde_json::from_slice(&with_bom.stdout).unwrap();
        assert_eq!(plain, with_bom, "{format}");
    }
    for format in ["markdown", "commonmark", "asciidoc"] {
        let output = run_with_stdin(
            &["-f", format, "-t", "json"],
            "\u{feff}\u{feff}# heading\n".as_bytes(),
            &home,
        );
        assert!(output.status.success());
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["t"], "Para", "{format}");
        assert_eq!(document["blocks"][0]["c"][0]["c"], "\u{feff}#", "{format}");
        let invalid = run_with_stdin(&["-f", format, "-t", "json"], b"\xef\xbb\xbf\xff", &home);
        assert!(!invalid.status.success(), "{format}");
    }
    let oversized = run_with_stdin(
        &["-f", "commonmark", "-t", "json", "--tab-stop=134217729"],
        b"\xef\xbb\xbf\t",
        &home,
    );
    assert!(!oversized.status.success());
    assert!(String::from_utf8_lossy(&oversized.stderr).contains("byte limit"));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn rst_tab_width_matches_pandoc_314() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let input = b"::\n\n\ta\tb\n";
    for (extra, expected) in [
        (vec![], "a   b"),
        (vec!["--tab-stop=8"], "a       b"),
        (vec!["--tab-stop=8", "--tab-stop=4"], "a   b"),
    ] {
        let mut args = vec!["-f", "rst", "-t", "json"];
        args.extend(extra);
        let output = run_with_stdin(&args, input, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["c"][1], expected);
    }
    let defaults = home.join("tabs.yaml");
    fs::write(&defaults, "from: rst\nto: json\ntab-stop: 8\n").unwrap();
    let output = run_with_stdin(&["--defaults", defaults.to_str().unwrap()], input, &home);
    assert!(output.status.success());
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(document["blocks"][0]["c"][1], "a       b");
    fs::write(&defaults, "from: rst\nto: json\npreserve-tabs: true\n").unwrap();
    let preserve_from_defaults =
        run_with_stdin(&["--defaults", defaults.to_str().unwrap()], input, &home);
    assert!(
        preserve_from_defaults.status.success(),
        "{}",
        String::from_utf8_lossy(&preserve_from_defaults.stderr)
    );
    let document: Value = serde_json::from_slice(&preserve_from_defaults.stdout).unwrap();
    assert_eq!(document["blocks"][0]["c"][1], "a\tb");
    let preserve = run_with_stdin(
        &["-f", "rst", "-t", "json", "--preserve-tabs"],
        input,
        &home,
    );
    assert!(
        preserve.status.success(),
        "{}",
        String::from_utf8_lossy(&preserve.stderr)
    );
    let document: Value = serde_json::from_slice(&preserve.stdout).unwrap();
    assert_eq!(document["blocks"][0]["c"][1], "a\tb");
    let oversized = run_with_stdin(
        &["-f", "rst", "-t", "json", "--tab-stop=67108865"],
        b"\t",
        &home,
    );
    assert!(!oversized.status.success());
    assert!(String::from_utf8_lossy(&oversized.stderr).contains("byte limit"));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn rejected_options_can_close_stdin_before_all_input_is_written() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let input = vec![b'x'; 1024 * 1024];
    let output = run_with_stdin(&["-f", "docbook", "--tab-stop=0"], &input, &home);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--tab-stop"));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn djot_tab_defaults_and_cli_overrides_match_pandoc_314() {
    let home = temp_path("djot-tab-defaults-home");
    let config = temp_path("djot-tab-defaults");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&config).unwrap();
    let defaults = config.join("defaults.yaml");
    fs::write(&defaults, "from: djot\nto: json\ntab-stop: 2\n").unwrap();
    let input = b"```\nalpha\tbeta\n```\n";
    for (extra_args, expected) in [
        (vec![], "alpha beta\n"),
        (vec!["--preserve-tabs"], "alpha\tbeta\n"),
        (
            vec!["--preserve-tabs=false", "--tab-stop=8"],
            "alpha   beta\n",
        ),
    ] {
        let mut args = vec!["--defaults", defaults.to_str().unwrap()];
        args.extend(extra_args);
        let output = run_with_stdin(&args, input, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["c"][1], expected);
    }
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(config).unwrap();
}

#[test]
fn mdoc_tab_defaults_and_cli_overrides_match_pandoc_314() {
    let home = temp_path("mdoc-tab-defaults-home");
    let config = temp_path("mdoc-tab-defaults");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&config).unwrap();
    let defaults = config.join("defaults.yaml");
    fs::write(&defaults, "from: mdoc\nto: json\ntab-stop: 2\n").unwrap();
    let input = b".Dd 2026-01-01\n.Dt TABS 1\n.Os\n.Sh EXAMPLES\n.Bd -literal\na\tb\n.Ed\n";
    for (extra_args, expected) in [
        (vec![], "a b\n"),
        (vec!["--preserve-tabs"], "a\tb\n"),
        (vec!["--preserve-tabs=false", "--tab-stop=8"], "a       b\n"),
    ] {
        let mut args = vec!["--defaults", defaults.to_str().unwrap()];
        args.extend(extra_args);
        let output = run_with_stdin(&args, input, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][1]["c"][1], expected);
    }
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(config).unwrap();
}

#[test]
fn typst_tab_defaults_and_cli_overrides_match_pandoc_314() {
    let home = temp_path("typst-tab-defaults-home");
    let config = temp_path("typst-tab-defaults");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&config).unwrap();
    let defaults = config.join("defaults.yaml");
    fs::write(&defaults, "from: typst\nto: json\ntab-stop: 2\n").unwrap();
    let input = b"```text\nalpha\tbeta\n```\n";
    for (extra_args, expected) in [
        (vec![], "alpha beta"),
        (vec!["--preserve-tabs"], "alpha\tbeta"),
        (
            vec!["--preserve-tabs=false", "--tab-stop=8"],
            "alpha   beta",
        ),
    ] {
        let mut args = vec!["--defaults", defaults.to_str().unwrap()];
        args.extend(extra_args);
        let output = run_with_stdin(&args, input, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["blocks"][0]["c"][1], expected);
    }
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(config).unwrap();
}

#[test]
fn reader_tab_defaults_and_cli_overrides_match_pandoc_314() {
    let home = temp_path("xml-tab-defaults-home");
    let config = temp_path("xml-tab-defaults");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&config).unwrap();
    for (format, source) in [
        (
            "docbook",
            b"<article><programlisting>\na\tb\n</programlisting></article>".as_slice(),
        ),
        (
            "jats",
            b"<article><body><preformat>\na\tb\n</preformat></body></article>".as_slice(),
        ),
        (
            "fb2",
            include_bytes!("../../folio-formats/tests/compat/fb2/reader/tab-options.fb2")
                .as_slice(),
        ),
        (
            "xml",
            include_bytes!("../../folio-formats/tests/compat/xmlast/reader/tab-options.xml")
                .as_slice(),
        ),
        (
            "native",
            include_bytes!("../../folio-formats/tests/compat/native/reader/tab-options.native")
                .as_slice(),
        ),
    ] {
        let defaults = config.join(format!("{format}.yaml"));
        fs::write(
            &defaults,
            format!("from: {format}\nto: json\ntab-stop: 2\n"),
        )
        .unwrap();
        let (expected_width_2, expected_width_8, expected_preserved) = match format {
            "fb2" => ("a  b", "a    b", "a\tb"),
            "xml" => ("a b", "a     b", "a\tb"),
            "native" => ("a b", "a   b", "a\tb"),
            "docbook" => ("a b", "a       b", "a\tb"),
            _ => ("\na b\n", "\na       b\n", "\na\tb\n"),
        };
        for (extra_args, expected) in [
            (vec![], expected_width_2),
            (vec!["--preserve-tabs"], expected_preserved),
            (
                vec!["--preserve-tabs=false", "--tab-stop=8"],
                expected_width_8,
            ),
        ] {
            let mut args = vec!["--defaults", defaults.to_str().unwrap()];
            args.extend(extra_args);
            let output = run_with_stdin(&args, source, &home);
            assert!(
                output.status.success(),
                "{format}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let document: Value = serde_json::from_slice(&output.stdout).unwrap();
            let actual = if format == "fb2" {
                &document["blocks"][0]["c"][1][0]["c"][2]["c"][1]
            } else {
                &document["blocks"][0]["c"][1]
            };
            assert_eq!(actual, expected, "{format}");
        }
    }
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(config).unwrap();
}

#[test]
fn docx_tab_defaults_and_cli_overrides_are_noops() {
    let home = temp_path("docx-tab-defaults-home");
    let config = temp_path("docx-tab-defaults");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&config).unwrap();
    let defaults = config.join("docx.yaml");
    fs::write(
        &defaults,
        "from: docx\nto: json\ntab-stop: 2\npreserve-tabs: true\n",
    )
    .unwrap();
    let source = include_bytes!("../../../tests/compat/docx/reader/ordinary-probe.docx");
    let expected: Value = serde_json::from_slice(include_bytes!(
        "../../../tests/compat/docx/reader/ordinary-probe.expected.json"
    ))
    .unwrap();
    for extra_args in [vec![], vec!["--preserve-tabs=false", "--tab-stop=8"]] {
        let mut args = vec!["--defaults", defaults.to_str().unwrap()];
        args.extend(extra_args);
        let output = run_with_stdin(&args, source, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(actual, expected);
    }
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(config).unwrap();
}

#[test]
fn invalid_tab_stop_fails_without_waiting_for_input() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let mut child = isolated_command(&home)
        .args(["-f", "markdown", "--tab-stop=0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(!status.success());
            break;
        }
        if std::time::Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("invalid tab stop waited for stdin EOF");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn math_method_aliases_render_target_specific_output_offline() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    for (option, expected, warning) in [
        ("--mathml", "<math display=", "Deprecated: --mathml"),
        (
            "--webtex",
            "latex.codecogs.com/png.latex",
            "Deprecated: --webtex",
        ),
        ("--katex", "class=\"math inline\"", "Deprecated: --katex"),
        ("--mathjax", "\\(x^2\\)", "Deprecated: --mathjax"),
        ("--gladtex", "<eq env=\"math\">", "Deprecated: --gladtex"),
    ] {
        let output = run_with_stdin(&["-f", "markdown", "-t", "html", option], b"$x^2$\n", &home);
        assert!(
            output.status.success(),
            "{option}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(expected),
            "{option}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(String::from_utf8_lossy(&output.stderr).contains(warning));
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn syntax_definition_changes_html_and_latex_tokenization() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let definition = format!(
        "{}/../folio-formats/tests/compat/highlighting/mini.syntax",
        env!("CARGO_MANIFEST_DIR")
    );
    let source = b"```mini\nlet \"glow\"\n```\n";
    let html = run_with_stdin(&["-f", "markdown", "-t", "html"], source, &home);
    assert!(
        html.status.success(),
        "{}",
        String::from_utf8_lossy(&html.stderr)
    );
    let html_text = String::from_utf8_lossy(&html.stdout);
    assert!(!html_text.contains("class=\"kw\""));

    let custom_html = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            "html",
            &format!("--syntax-definition={definition}"),
        ],
        source,
        &home,
    );
    assert!(
        custom_html.status.success(),
        "{}",
        String::from_utf8_lossy(&custom_html.stderr)
    );
    let custom_html_text = String::from_utf8_lossy(&custom_html.stdout);
    assert!(
        custom_html_text.contains("<span class=\"kw\">let</span>"),
        "{custom_html_text}"
    );
    assert!(
        custom_html_text.contains("<span class=\"st\">&quot;glow&quot;</span>"),
        "{custom_html_text}"
    );

    let custom_latex = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            "latex",
            &format!("--syntax-definition={definition}"),
        ],
        source,
        &home,
    );
    assert!(
        custom_latex.status.success(),
        "{}",
        String::from_utf8_lossy(&custom_latex.stderr)
    );
    let latex_text = String::from_utf8_lossy(&custom_latex.stdout);
    assert!(latex_text.contains("\\KeywordTok{let}"), "{latex_text}");
    assert!(latex_text.contains("\\StringTok{\"glow\"}"), "{latex_text}");

    let misplaced = home.join("misplaced-context.syntax");
    fs::write(
        &misplaced,
        "<language name='Mini' extensions='mini'><context name='Normal'><StringDetect String='x' attribute='Keyword'></StringDetect></context></language>",
    )
    .unwrap();
    let invalid = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            "html",
            &format!("--syntax-definition={}", misplaced.display()),
        ],
        source,
        &home,
    );
    assert!(!invalid.status.success());
    assert!(
        String::from_utf8_lossy(&invalid.stderr)
            .contains("<context> is not allowed at this Skylighting XML path")
    );
    assert!(invalid.stdout.is_empty());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn repeated_syntax_definitions_support_multiple_local_languages() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let highlighting_dir = format!(
        "{}/../folio-formats/tests/compat/highlighting",
        env!("CARGO_MANIFEST_DIR")
    );
    let mini = format!("{highlighting_dir}/mini.syntax");
    let other = format!("{highlighting_dir}/other.syntax");
    let source = b"```mini\nlet\n```\n\n```other\ngo\n```\n";
    let output = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            "html",
            &format!("--syntax-definition={mini}"),
            &format!("--syntax-definition={mini}"),
            &format!("--syntax-definition={other}"),
        ],
        source,
        &home,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = String::from_utf8_lossy(&output.stdout);
    assert!(html.contains("<span class=\"kw\">let</span>"), "{html}");
    assert!(html.contains("<span class=\"kw\">go</span>"), "{html}");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn reference_doc_passes_selected_odt_styles_through_and_rejects_other_targets() {
    use std::io::Cursor;
    use zip::ZipArchive;

    let home = temp_path("reference-doc");
    fs::create_dir_all(&home).unwrap();
    let fixture_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../folio-formats/tests/compat/odt/writer/reference-doc");
    for (name, marker) in [
        ("reference-a.odt", "StandardA"),
        ("reference-b.odt", "StandardB"),
    ] {
        let reference_path = fixture_dir.join(name);
        let output = run_with_stdin(
            &[
                "-f",
                "markdown",
                "-t",
                "odt",
                "--reference-doc",
                reference_path.to_str().unwrap(),
            ],
            b"Reference text.\n",
            &home,
        );
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut generated = ZipArchive::new(Cursor::new(output.stdout)).unwrap();
        let mut styles = String::new();
        generated
            .by_name("styles.xml")
            .unwrap()
            .read_to_string(&mut styles)
            .unwrap();
        assert!(styles.contains(marker), "{styles}");
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn track_changes_modes_are_odt_writer_noops_only() {
    use std::io::Cursor;
    use zip::ZipArchive;

    let home = temp_path("track-changes");
    fs::create_dir_all(&home).unwrap();
    let source = fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../folio-formats/tests/compat/odt/writer/ordinary.json"
    ))
    .unwrap();
    let read_parts = |bytes: Vec<u8>| {
        let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
        ["content.xml", "styles.xml", "META-INF/manifest.xml"]
            .into_iter()
            .map(|name| {
                let mut member = Vec::new();
                archive
                    .by_name(name)
                    .unwrap()
                    .read_to_end(&mut member)
                    .unwrap();
                (name, member)
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let baseline = run_with_stdin(&["-f", "json", "-t", "odt"], &source, &home);
    assert!(
        baseline.status.success(),
        "{}",
        String::from_utf8_lossy(&baseline.stderr)
    );
    let baseline_parts = read_parts(baseline.stdout);
    for mode in ["accept", "reject", "all"] {
        let option = format!("--track-changes={mode}");
        let output = run_with_stdin(&["-f", "json", "-t", "odt", &option], &source, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(read_parts(output.stdout), baseline_parts, "{mode}");
    }
    let unsupported = run_with_stdin(
        &["-f", "json", "-t", "html", "--track-changes=accept"],
        &source,
        &home,
    );
    assert!(!unsupported.status.success());
    assert!(
        String::from_utf8_lossy(&unsupported.stderr)
            .contains("--track-changes is supported when reading docx or odt, or writing odt")
    );
    let docx = fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/compat/docx/reader/revision-policy.docx"
    ))
    .unwrap();
    for (mode, included, excluded) in [
        ("accept", "inserted", "deleted"),
        ("reject", "deleted", "inserted"),
    ] {
        let option = format!("--track-changes={mode}");
        let output = run_with_stdin(&["-f", "docx", "-t", "json", &option], &docx, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json = String::from_utf8_lossy(&output.stdout);
        assert!(json.contains(included), "{json}");
        assert!(!json.contains(excluded), "{json}");
    }
    let all = run_with_stdin(
        &["-f", "docx", "-t", "json", "--track-changes=all"],
        &docx,
        &home,
    );
    assert!(
        all.status.success(),
        "{}",
        String::from_utf8_lossy(&all.stderr)
    );
    let all_json = String::from_utf8_lossy(&all.stdout);
    assert!(
        all_json.contains("insertion") && all_json.contains("deletion"),
        "{all_json}"
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn slide_level_is_a_noop_for_non_slide_writers() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let input = b"# Title\n\nA paragraph.\n";
    let baseline = run_with_stdin(&["-f", "markdown", "-t", "html"], input, &home);
    let selected = run_with_stdin(
        &["-f", "markdown", "-t", "html", "--slide-level=2"],
        input,
        &home,
    );
    assert!(baseline.status.success());
    assert!(selected.status.success());
    assert_eq!(selected.stdout, baseline.stdout);
    fs::remove_dir_all(home).unwrap();
}

/// Statuses observed with Pandoc 3.14 for the same malformed inputs.
#[test]
fn unreadable_documents_exit_with_pandoc_statuses_and_no_usage_text() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    for (format, input, status) in [
        ("json", &b"{"[..], 64),
        ("native", b"[", 64),
        ("docbook", b"<a><b></a>", 44),
        ("docx", b"not a zip archive", 63),
        ("odt", b"not a zip archive", 64),
        ("ipynb", b"{", 93),
    ] {
        let output = run_with_stdin(&["-f", format, "-t", "html"], input, &home);
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(status), "{format}: {error}");
        assert!(!error.contains("Usage:"), "{format}: {error}");
        assert!(output.stdout.is_empty(), "{format}");
    }
    let usage = run_with_stdin(&["--no-such-option"], b"", &home);
    assert_eq!(usage.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&usage.stderr).contains("Usage:"));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn section_switches_accept_values_and_name_unimplemented_writers() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let run = |arguments: &[&str]| {
        let mut all = vec!["-f", "markdown", "-t"];
        all.extend_from_slice(arguments);
        run_with_stdin(&all, b"# Title\n\n- item\n", &home)
    };
    let plain = run(&["html"]);
    let numbered = run(&["html", "-N", "-i"]);
    assert!(plain.status.success() && numbered.status.success());
    let text = String::from_utf8_lossy(&numbered.stdout).into_owned();
    assert!(text.contains("header-section-number"), "{text}");
    assert!(text.contains("<ul class=\"incremental\">"), "{text}");
    // The last value wins.
    let disabled = run(&[
        "html",
        "-N",
        "--number-sections=false",
        "--incremental=false",
    ]);
    assert_eq!(disabled.stdout, plain.stdout);

    for (arguments, message) in [
        (
            ["html", "--lof=maybe"],
            "Argument of --lof must be either true or false",
        ),
        (
            ["epub", "--section-divs"],
            "--section-divs is not implemented for epub output yet",
        ),
        (
            ["epub", "--lot"],
            "--list-of-figures/--list-of-tables is not implemented for epub output yet",
        ),
    ] {
        let output = run(&arguments);
        assert!(!output.status.success(), "{arguments:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(message), "{arguments:?}: {error}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn unsupported_conversion_options_fail_explicitly() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    for option in [
        "--citation-abbreviations=abbrev.yaml",
        "--natbib",
        "--biblatex",
    ] {
        let output = run_with_stdin(&["-f", "markdown", "-t", "html", option], b"text\n", &home);
        assert!(!output.status.success(), "{option} unexpectedly succeeded");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("unknown option"),
            "{option} did not fail explicitly: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stdout.is_empty(), "{option} wrote partial output");
    }
    let unsupported_reference = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            "html",
            "--reference-doc=reference.odt",
        ],
        b"text\n",
        &home,
    );
    assert!(!unsupported_reference.status.success());
    assert!(
        String::from_utf8_lossy(&unsupported_reference.stderr)
            .contains("--reference-doc is only supported when writing odt, fodt or docx")
    );
    assert!(unsupported_reference.stdout.is_empty());
    let target = "pptx";
    let unavailable_office_target = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            target,
            "--reference-doc=reference.odt",
        ],
        b"text\n",
        &home,
    );
    assert!(
        !unavailable_office_target.status.success(),
        "--reference-doc unexpectedly succeeded for {target}"
    );
    assert!(
        String::from_utf8_lossy(&unavailable_office_target.stderr)
            .contains("--reference-doc is only supported when writing odt, fodt or docx"),
        "{target}: {}",
        String::from_utf8_lossy(&unavailable_office_target.stderr)
    );
    assert!(
        unavailable_office_target.stdout.is_empty(),
        "{target} wrote partial output"
    );

    let unsafe_engine_option = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            "pdf",
            "--pdf-engine-opt=-shell-escape",
        ],
        b"text\n",
        &home,
    );
    assert!(!unsafe_engine_option.status.success());
    assert!(
        String::from_utf8_lossy(&unsafe_engine_option.stderr)
            .contains("unsupported --pdf-engine-opt")
    );
    assert!(unsafe_engine_option.stdout.is_empty());

    let wrong_engine_option_target = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            "html",
            "--pdf-engine-opt=-file-line-error",
        ],
        b"text\n",
        &home,
    );
    assert!(!wrong_engine_option_target.status.success());
    assert!(
        String::from_utf8_lossy(&wrong_engine_option_target.stderr).contains("only for PDF output")
    );
    assert!(wrong_engine_option_target.stdout.is_empty());

    let unsupported_engine_option = run_with_stdin(
        &[
            "-f",
            "markdown",
            "-t",
            "pdf",
            "--pdf-engine=weasyprint",
            "--pdf-engine-opt=-file-line-error",
        ],
        b"text\n",
        &home,
    );
    assert!(!unsupported_engine_option.status.success());
    assert!(
        String::from_utf8_lossy(&unsupported_engine_option.stderr)
            .contains("supported only for pdflatex, xelatex, and lualatex")
    );
    assert!(unsupported_engine_option.stdout.is_empty());

    let offline_webtex = run_with_stdin(
        &["-f", "markdown", "-t", "html", "--math-method=webtex"],
        b"$x^2$\n",
        &home,
    );
    assert!(offline_webtex.status.success());
    let html = String::from_utf8_lossy(&offline_webtex.stdout);
    assert!(html.contains("https://latex.codecogs.com/png.latex?"));
    assert!(html.contains("%5Ctextstyle%20x%5E2"));
    assert!(offline_webtex.stderr.is_empty());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn help_and_version_are_process_level_commands() {
    let help = Command::new(binary()).arg("--help").output().unwrap();
    assert!(help.status.success());
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(help_text.contains("Usage: folioforge"));
    assert!(help_text.contains("--metadata-file FILE"));

    let version = Command::new(binary()).arg("--version").output().unwrap();
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("folioforge "));
}

#[test]
fn conversion_option_ledger_records_owner_behavior_and_check() {
    let manifest: Value =
        serde_json::from_str(include_str!("../../../compat/3.14/manifest.json")).unwrap();
    let options = manifest["conversion_options"].as_array().unwrap();
    assert!(!options.is_empty());
    for option in options {
        for field in ["option", "default", "owner", "status", "check"] {
            assert!(
                option[field]
                    .as_str()
                    .is_some_and(|value| !value.is_empty()),
                "conversion option is missing {field}: {option}"
            );
        }
    }
    let ipynb = options
        .iter()
        .find(|option| option["option"] == "--ipynb-output")
        .unwrap();
    assert!(ipynb["owner"].as_str().unwrap().contains("folio-cli"));
    assert!(ipynb["owner"].as_str().unwrap().contains("reader::ipynb"));
    assert!(ipynb["default"].as_str().unwrap().contains("best"));
    for feature in manifest["non_conversion_cli_features"].as_array().unwrap() {
        for field in ["option", "owner", "behavior", "check"] {
            assert!(
                feature[field]
                    .as_str()
                    .is_some_and(|value| !value.is_empty()),
                "non-conversion CLI feature is missing {field}: {feature}"
            );
        }
    }
}

#[test]
fn json_to_json_from_stdin_to_stdout_preserves_the_pandoc_ast() {
    let mut child = Command::new(binary())
        .args(["-f", "json", "-t", "json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(PANDOC_JSON).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Value = serde_json::from_slice(PANDOC_JSON).unwrap();
    let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn json_conversion_keeps_link_fragments_as_written() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let input = serde_json::json!({
        "pandoc-api-version": [1, 23, 1, 2],
        "meta": {},
        "blocks": [
            {"t": "Header", "c": [1, ["custom-section", [], []], [{"t": "Str", "c": "Cross References"}]]},
            {"t": "Para", "c": [{"t": "Link", "c": [["", [], []], [{"t": "Str", "c": "jump"}], ["#Cross References", ""]]}]}
        ]
    });
    let output = run_with_stdin(
        &["-f", "json", "-t", "json"],
        input.to_string().as_bytes(),
        &home,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(actual["blocks"][1]["c"][0]["c"][2][0], "#Cross References");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn csljson_writer_accepts_standalone_and_emits_bibliography_array() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let fragment = run_with_stdin(
        &["-f", "json", "-t", "csljson"],
        CSL_FIELD_NOTES_JSON,
        &home,
    );
    assert!(
        fragment.status.success(),
        "{}",
        String::from_utf8_lossy(&fragment.stderr)
    );
    assert_eq!(fragment.stdout, CSL_FIELD_NOTES_OUTPUT);

    let standalone = run_with_stdin(
        &["-f", "json", "-t", "csljson", "--standalone"],
        CSL_FIELD_NOTES_JSON,
        &home,
    );
    assert!(
        standalone.status.success(),
        "{}",
        String::from_utf8_lossy(&standalone.stderr)
    );
    assert_eq!(standalone.stdout, CSL_FIELD_NOTES_OUTPUT);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn standalone_json_output_matches_reference_and_drops_the_final_newline() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let run = |args: &[&str]| {
        let output = isolated_command(&home)
            .args(args)
            .arg(MARKDOWN_HTML_SOURCE_PATH)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    // Pandoc 3.14 `-s -t json` emits the oracle AST without its final
    // newline; the markdown reader ignores -s.
    let fragment = run(&["-f", "markdown", "-t", "json"]);
    let standalone = run(&["-s", "-f", "markdown", "-t", "json"]);
    assert!(fragment.ends_with(b"}\n"));
    assert!(standalone.ends_with(b"]}"));
    assert_eq!(standalone, fragment[..fragment.len() - 1]);
    assert_eq!(
        serde_json::from_slice::<Value>(&standalone).unwrap(),
        serde_json::from_slice::<Value>(MARKDOWN_HTML_ORACLE).unwrap()
    );
    // Custom template inputs stay unsupported for JSON output.
    let templated = isolated_command(&home)
        .args(["-s", "-f", "markdown", "-t", "json", "-V", "x=y"])
        .arg(MARKDOWN_HTML_SOURCE_PATH)
        .output()
        .unwrap();
    assert!(!templated.status.success());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn standalone_t2t_input_reads_the_three_line_header() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let fixtures = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../folio-formats/tests/compat/t2t/reader"
    );
    let source = fs::read(format!("{fixtures}/header.t2t")).unwrap();
    for (args, expected) in [
        (
            &["-s", "-f", "t2t", "-t", "json"][..],
            "header.standalone.expected.json",
        ),
        (&["-f", "t2t", "-t", "json"][..], "header.expected.json"),
    ] {
        let output = run_with_stdin(args, &source, &home);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            serde_json::from_slice::<Value>(&fs::read(format!("{fixtures}/{expected}")).unwrap())
                .unwrap(),
            "{args:?}"
        );
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn bibliography_writers_accept_standalone_and_preserve_profile_output() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    for (format, expected) in [
        ("bibtex", BIBTEX_FIELD_NOTES_OUTPUT),
        ("biblatex", BIBLATEX_FIELD_NOTES_OUTPUT),
    ] {
        let fragment = run_with_stdin(&["-f", "json", "-t", format], BIB_FIELD_NOTES_JSON, &home);
        assert!(
            fragment.status.success(),
            "{format}: {}",
            String::from_utf8_lossy(&fragment.stderr)
        );
        assert_eq!(fragment.stdout, expected, "{format}");

        let standalone = run_with_stdin(
            &["-f", "json", "-t", format, "--standalone"],
            BIB_FIELD_NOTES_JSON,
            &home,
        );
        assert!(
            standalone.status.success(),
            "{format}: {}",
            String::from_utf8_lossy(&standalone.stderr)
        );
        assert_eq!(standalone.stdout, expected, "{format}");
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn standalone_plain_uses_bundled_template_and_metadata_overrides() {
    let mut child = Command::new(binary())
        .args(["-f", "json", "-t", "plain", "-s", "-M", "title=Override"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(TEMPLATE_JSON)
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"Override\nAda; Lin\n\n\nbody\n");
}

#[test]
fn standalone_latex_accepts_its_minimal_native_shell() {
    let home = temp_path("home");
    fs::create_dir_all(&home).unwrap();
    let output = run_with_stdin(
        &["-f", "json", "-t", "latex", "--standalone"],
        include_bytes!("../../folio-formats/tests/compat/latex/writer/ordinary-report.json"),
        &home,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.starts_with("\\documentclass{article}\n"));
    assert!(output.contains("\\providecommand{\\tightlist}"));
    assert!(output.contains("\\begin{document}\n\\section{Release summary}"));
    assert!(output.ends_with("\\end{document}\n"));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn standalone_html_accepts_its_native_shell_and_title_metadata() {
    let mut child = Command::new(binary())
        .args(["-f", "json", "-t", "html5", "--standalone"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(TEMPLATE_JSON)
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = String::from_utf8(output.stdout).unwrap();
    assert!(html.starts_with("<!DOCTYPE html>"));
    assert!(html.contains("<title>Reference</title>"));
    assert!(html.contains("<body><p>body</p>"));
    assert!(html.ends_with("</body></html>"));
}

#[test]
fn custom_template_uses_data_directory_metadata_and_body_includes() {
    let data_dir = temp_path("data");
    let templates = data_dir.join("templates");
    fs::create_dir_all(&templates).unwrap();
    fs::write(
        templates.join("custom.template"),
        "$lang$|$include-before$|$title$|$body$|$include-after$",
    )
    .unwrap();
    let before = temp_path("before.txt");
    let after = temp_path("after.txt");
    fs::write(&before, "before").unwrap();
    fs::write(&after, "after").unwrap();
    let mut child = Command::new(binary())
        .args(["-f", "json", "-t", "plain", "--template", "custom"])
        .arg("--data-dir")
        .arg(&data_dir)
        .args([
            "-M",
            "title=Override",
            "-V",
            "title=Variable",
            "--lang",
            "fr",
            "--include-before-body",
        ])
        .arg(&before)
        .arg("--include-after-body")
        .arg(&after)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(TEMPLATE_JSON)
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"fr|before|Variable|body\n\n|after");
    fs::remove_file(before).unwrap();
    fs::remove_file(after).unwrap();
    fs::remove_dir_all(data_dir).unwrap();
}

#[test]
fn markdown_json_html_pipeline_matches_direct_file_and_stdin() {
    let home = temp_path("empty-home");
    fs::create_dir_all(&home).unwrap();
    let ast_path = temp_path("markdown-html.json");
    let chained_path = temp_path("chained.html");
    let direct_path = temp_path("direct.html");

    let markdown_to_json = isolated_command(&home)
        .args(["-f", "markdown", "-t", "json"])
        .arg(MARKDOWN_HTML_SOURCE_PATH)
        .arg("-o")
        .arg(&ast_path)
        .output()
        .unwrap();
    assert!(markdown_to_json.status.success());
    assert!(markdown_to_json.stdout.is_empty());
    assert!(markdown_to_json.stderr.is_empty());
    let generated_ast = fs::read(&ast_path).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&generated_ast).unwrap(),
        serde_json::from_slice::<Value>(MARKDOWN_HTML_ORACLE).unwrap()
    );

    let json_to_html = isolated_command(&home)
        .args(["-f", "json", "-t", "html", "-o"])
        .arg(&chained_path)
        .arg(&ast_path)
        .output()
        .unwrap();
    assert!(json_to_html.status.success());
    assert!(json_to_html.stdout.is_empty());
    assert!(json_to_html.stderr.is_empty());

    let direct_markdown_to_html = isolated_command(&home)
        .args(["-f", "markdown", "-t", "html", "-o"])
        .arg(&direct_path)
        .arg(MARKDOWN_HTML_SOURCE_PATH)
        .output()
        .unwrap();
    assert!(direct_markdown_to_html.status.success());
    assert!(direct_markdown_to_html.stdout.is_empty());
    assert!(direct_markdown_to_html.stderr.is_empty());

    let chained_html = fs::read(&chained_path).unwrap();
    let direct_html = fs::read(&direct_path).unwrap();
    assert_eq!(direct_html, chained_html);
    let rendered = String::from_utf8(direct_html.clone()).unwrap();
    for expected in [
        "<h1 id=\"café-notes\">Café notes</h1>",
        "<ul>",
        "href=\"https://example.org/map\"",
        "&lt;tag&gt;",
        "<pre><code>&lt;div&gt;literal &lt; stays code&lt;/div&gt;</code></pre>",
    ] {
        assert!(
            rendered.contains(expected),
            "HTML output missing {expected:?}"
        );
    }

    let markdown_to_json_stdin = run_with_stdin(
        &["-f", "markdown", "-t", "json", "-"],
        MARKDOWN_HTML_SOURCE,
        &home,
    );
    assert!(markdown_to_json_stdin.status.success());
    assert!(markdown_to_json_stdin.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&markdown_to_json_stdin.stdout).unwrap(),
        serde_json::from_slice::<Value>(MARKDOWN_HTML_ORACLE).unwrap()
    );
    let json_to_html_stdin = run_with_stdin(
        &["-f", "json", "-t", "html", "-"],
        &markdown_to_json_stdin.stdout,
        &home,
    );
    assert!(json_to_html_stdin.status.success());
    assert!(json_to_html_stdin.stderr.is_empty());
    let direct_html_stdin = run_with_stdin(
        &["-f", "markdown", "-t", "html", "-"],
        MARKDOWN_HTML_SOURCE,
        &home,
    );
    assert!(direct_html_stdin.status.success());
    assert!(direct_html_stdin.stderr.is_empty());
    assert_eq!(json_to_html_stdin.stdout, direct_html_stdin.stdout);
    assert_eq!(direct_html_stdin.stdout, direct_html);

    fs::remove_file(ast_path).unwrap();
    fs::remove_file(chained_path).unwrap();
    fs::remove_file(direct_path).unwrap();
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn ms_cli_supports_standalone_and_pdf_engine_link_options() {
    let input = temp_path("ms-field-notes.json");
    fs::write(&input, MS_FIELD_NOTES_JSON).unwrap();

    let groff = Command::new(binary())
        .args(["-f", "json", "-t", "ms", "--pdf-engine=groff"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(groff.status.success());
    assert!(groff.stderr.is_empty());
    let groff_text = String::from_utf8(groff.stdout).unwrap();
    assert!(groff_text.contains(".pdfhref L -D \"overview\""));
    assert!(groff_text.contains(".pdfhref W -D \"https://example.org/river/log\""));

    let standalone = Command::new(binary())
        .args(["-f", "json", "-t", "ms", "--standalone"])
        .arg(&input)
        .output()
        .unwrap();
    assert!(standalone.status.success());
    assert!(standalone.stderr.is_empty());
    let standalone_text = String::from_utf8(standalone.stdout).unwrap();
    assert!(standalone_text.starts_with(".EQ\ndelim @@\n.EN\n.TL\nRiver Survey Field Notes\n"));

    fs::remove_file(input).unwrap();
}

#[test]
fn json_file_conversion_uses_suffixes_and_stages_output() {
    let input = temp_path("source.json");
    let output = temp_path("result.json");
    fs::write(&input, PANDOC_JSON).unwrap();
    let result = Command::new(binary())
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let expected: Value = serde_json::from_slice(PANDOC_JSON).unwrap();
    let actual: Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(actual, expected);
    fs::remove_file(input).unwrap();
    fs::remove_file(output).unwrap();
}

#[test]
fn explicit_formats_override_unrecognized_filename_suffixes() {
    let input = temp_path("source.unknown");
    let output = temp_path("result.unknown");
    fs::write(&input, PANDOC_JSON).unwrap();
    let result = Command::new(binary())
        .args(["-f", "json", "-t", "json", "-o"])
        .arg(&output)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&output).unwrap()).unwrap(),
        serde_json::from_slice::<Value>(PANDOC_JSON).unwrap()
    );
    fs::remove_file(input).unwrap();
    fs::remove_file(output).unwrap();
}

/// What a list command prints for a registered-names file: sorted, one name per line.
fn listing(names: &str) -> String {
    let mut names: Vec<&str> = names.lines().filter(|name| !name.is_empty()).collect();
    names.sort_unstable();
    names.dedup();
    names.iter().map(|name| format!("{name}\n")).collect()
}

#[test]
fn list_commands_advertise_only_live_directional_adapters() {
    let input = Command::new(binary())
        .arg("--list-input-formats")
        .output()
        .unwrap();
    assert!(input.status.success());
    assert_eq!(
        String::from_utf8(input.stdout).unwrap(),
        listing(include_str!(
            "../../folio-formats/tests/registered-readers.txt"
        ))
    );

    let output = Command::new(binary())
        .arg("--list-output-formats")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        listing(include_str!(
            "../../folio-formats/tests/registered-writers.txt"
        ))
    );
}

#[test]
fn list_commands_reject_table_of_contents_conversion_options() {
    for args in [
        vec!["--list-output-formats", "--toc"],
        vec!["--list-output-formats", "--table-of-contents"],
        vec!["--list-output-formats", "--toc-depth", "2"],
        vec!["--list-input-formats", "--toc-depth=2"],
    ] {
        let result = Command::new(binary()).args(args).output().unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&result.stderr)
                .contains("--list-* cannot be combined with a conversion")
        );
    }
}

#[cfg(unix)]
#[test]
fn pdf_suffix_inference_runs_the_selected_engine_and_writes_binary_output() {
    use std::os::unix::fs::PermissionsExt;

    let home = temp_path("home");
    let engine_dir = temp_path("engine");
    let output_path = temp_path("result.pdf");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&engine_dir).unwrap();
    let engine = engine_dir.join("pdflatex");
    fs::write(
        &engine,
        "#!/bin/sh\nprintf '%%PDF-stub\\n' > document.pdf\n",
    )
    .unwrap();
    let mut permissions = fs::metadata(&engine).unwrap().permissions();
    permissions.set_mode(0o700);
    fs::set_permissions(&engine, permissions).unwrap();

    let result = run_with_stdin(
        &[
            "-f",
            "json",
            "-o",
            output_path.to_str().unwrap(),
            "--pdf-engine",
            engine.to_str().unwrap(),
        ],
        include_bytes!("../../folio-formats/tests/compat/pdf/writer/ordinary-report.json"),
        &home,
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(fs::read(&output_path).unwrap().starts_with(b"%PDF-stub"));
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(engine_dir).unwrap();
    fs::remove_file(output_path).unwrap();
}

#[test]
fn unknown_formats_and_invalid_extensions_exit_nonzero() {
    for args in [
        vec!["-f", "unknown", "-t", "json"],
        vec!["-f", "json", "-t", "markdown"],
        vec!["-f", "org+raw_tex", "-t", "json"],
        vec!["-f", "json+not-real", "-t", "json"],
    ] {
        let result = Command::new(binary()).args(args).output().unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn malformed_input_does_not_create_or_truncate_output() {
    let input = temp_path("bad.json");
    let existing_output = temp_path("existing.json");
    let new_output = temp_path("new.json");
    fs::write(&input, br#"{"pandoc-api-version":[1,23,1,2]}"#).unwrap();
    fs::write(&existing_output, b"preserve me").unwrap();
    let existing = Command::new(binary())
        .args(["-f", "json", "-t", "json", "-o"])
        .arg(&existing_output)
        .arg(&input)
        .output()
        .unwrap();
    assert!(!existing.status.success());
    assert_eq!(fs::read(&existing_output).unwrap(), b"preserve me");

    let fresh = Command::new(binary())
        .args(["-f", "json", "-t", "json", "-o"])
        .arg(&new_output)
        .arg(&input)
        .output()
        .unwrap();
    assert!(!fresh.status.success());
    assert!(!new_output.exists());
    assert!(fresh.stdout.is_empty());

    fs::remove_file(input).unwrap();
    fs::remove_file(existing_output).unwrap();
}

#[test]
fn bad_stdin_fails_before_writing_stdout() {
    let result = Command::new(binary())
        .args(["-f", "json", "-t", "json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map(|mut child| {
            child.stdin.take().unwrap().write_all(b"not json").unwrap();
            child.wait_with_output().unwrap()
        })
        .unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
}
