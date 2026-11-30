use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_ID: AtomicU64 = AtomicU64::new(0);
const PANDOC_JSON: &[u8] =
    include_bytes!("../../folio-formats/tests/fixtures/pandoc-1.23.1.2-all-constructors.json");
const TEMPLATE_JSON: &[u8] =
    include_bytes!("../../folio-formats/tests/compat/templates/metadata.json");

fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_folioforge"))
}

fn temp_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "folioforge-cli-{}-{}-{label}",
        std::process::id(),
        TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ))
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

#[test]
fn list_commands_advertise_only_live_directional_adapters() {
    let input = Command::new(binary())
        .arg("--list-input-formats")
        .output()
        .unwrap();
    assert!(input.status.success());
    assert_eq!(
        input.stdout,
        b"json\nmarkdown\nmarkdown_github\nmarkdown_mmd\nmarkdown_phpextra\nmarkdown_strict\n"
    );

    let output = Command::new(binary())
        .arg("--list-output-formats")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        b"ansi\nbbcode\nbbcode_fluxbb\nbbcode_hubzilla\nbbcode_phpbb\nbbcode_steam\nbbcode_xenforo\ndokuwiki\nhtml\nhtml4\nhtml5\njira\njson\nman\nmarkua\nmediawiki\nplain\ntexinfo\nvimdoc\nxwiki\nzimwiki\n"
    );
}

#[test]
fn unknown_formats_and_invalid_extensions_exit_nonzero() {
    for args in [
        vec!["-f", "unknown", "-t", "json"],
        vec!["-f", "json", "-t", "markdown"],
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
