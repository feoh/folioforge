mod common;

use common::{isolated_command, temp_path};
use std::fs;
use std::path::PathBuf;

const IMAGE: &[u8] = include_bytes!("../../folio-formats/tests/compat/options/gate.png");

fn image_directory(label: &str) -> PathBuf {
    let directory = temp_path(label);
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("source.md"), "![Gate](gate.png)\n").unwrap();
    fs::write(directory.join("gate.png"), IMAGE).unwrap();
    directory
}

#[test]
fn empty_extract_media_clears_earlier_extraction_and_keeps_the_source_url() {
    let directory = image_directory("extract-media-reset");
    let convert = |extra: &[&str]| {
        let output = isolated_command(&directory)
            .current_dir(&directory)
            .args(["-f", "markdown", "-t", "html", "--extract-media=assets"])
            .args(extra)
            .arg("source.md")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stderr.is_empty());
        String::from_utf8(output.stdout).unwrap()
    };
    let reset = convert(&["--extract-media="]);
    assert!(reset.contains("src=\"gate.png\""), "{reset}");
    assert!(!directory.join("assets").exists());

    let enabled = convert(&[]);
    assert!(enabled.contains("src=\"assets/gate.png\""), "{enabled}");
    assert_eq!(fs::read(directory.join("assets/gate.png")).unwrap(), IMAGE);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn pictures_inside_packages_are_extracted_and_embedded() {
    let directory = image_directory("extract-media-packages");
    let convert = |args: &[&str]| {
        let output = isolated_command(&directory)
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args:?}: {errors}");
        String::from_utf8(output.stdout).unwrap()
    };
    for format in ["docx", "odt", "fodt", "epub", "pptx"] {
        let package = format!("package.{format}");
        convert(&["-t", format, "-o", &package, "source.md"]);

        let extract = format!("--extract-media={format}-media");
        let html = convert(&["-f", format, "-t", "html", &extract, &package]);
        let source = html
            .split("src=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_else(|| panic!("{format}: {html}"));
        assert!(source.starts_with(&format!("{format}-media/")), "{source}");
        assert_eq!(fs::read(directory.join(source)).unwrap(), IMAGE, "{format}");

        let html = convert(&[
            "-f",
            format,
            "-t",
            "html",
            "--standalone",
            "--embed-resources",
            &package,
        ]);
        assert!(html.contains("src=\"data:image/png;base64,"), "{format}");
    }
    fs::remove_dir_all(directory).unwrap();
}

#[cfg(unix)]
#[test]
fn extraction_refuses_an_existing_fifo_without_waiting_for_a_reader() {
    use std::os::unix::fs::FileTypeExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let directory = image_directory("extract-media-fifo");
    fs::create_dir(directory.join("assets")).unwrap();
    let fifo = directory.join("assets/gate.png");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let mut child = isolated_command(&directory)
        .current_dir(&directory)
        .args([
            "-f",
            "markdown",
            "-t",
            "html",
            "--extract-media=assets",
            "source.md",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            fs::remove_dir_all(&directory).unwrap();
            panic!("a stable FIFO blocked media extraction");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(stderr.contains("not a regular file"), "{stderr}");
    assert!(fs::symlink_metadata(&fifo).unwrap().file_type().is_fifo());
    fs::remove_dir_all(directory).unwrap();
}
