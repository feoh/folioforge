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

/// Only `.zip` in lower case makes an archive, and only if there is something
/// to put into it. An empty name is the working directory.
#[test]
fn the_name_decides_where_media_goes() {
    let directory = image_directory("extract-media-names");
    fs::create_dir(directory.join("other")).unwrap();
    fs::rename(directory.join("gate.png"), directory.join("other/gate.png")).unwrap();
    fs::write(directory.join("text.md"), "low tide\n").unwrap();
    let convert = |arguments: &[&str]| {
        isolated_command(&directory)
            .current_dir(&directory)
            .args(["-t", "html", "--resource-path=other"])
            .args(arguments)
            .output()
            .unwrap()
    };
    let html = |arguments: &[&str]| {
        let output = convert(arguments);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{arguments:?}: {errors}");
        String::from_utf8(output.stdout).unwrap()
    };
    // Not `media.ZIP`, which is `media.zip` where the case of names is ignored.
    let page = html(&["source.md", "--extract-media=folder.ZIP"]);
    assert!(page.contains("src=\"folder.ZIP/gate.png\""), "{page}");
    assert_eq!(
        fs::read(directory.join("folder.ZIP/gate.png")).unwrap(),
        IMAGE
    );
    let page = html(&["source.md", "--extract-media=media.zip"]);
    assert!(page.contains("src=\"./gate.png\""), "{page}");
    assert!(directory.join("media.zip").is_file());
    html(&["text.md", "--extract-media=empty.zip"]);
    assert!(!directory.join("empty.zip").exists());

    let here = directory.join("gate.png");
    let page = html(&["source.md", "--extract-media="]);
    assert!(page.contains("src=\"gate.png\""), "{page}");
    assert_eq!(fs::read(&here).unwrap(), IMAGE);
    html(&["source.md", "--extract-media="]);
    // Pandoc would put the other picture in its place.
    fs::write(&here, "a file of the user").unwrap();
    let refused = convert(&["source.md", "--extract-media="]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("gate.png is there"));
    assert_eq!(fs::read(&here).unwrap(), b"a file of the user");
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

#[test]
fn verbose_names_each_image_as_often_as_it_is_read() {
    let directory = image_directory("verbose-images");
    let source = "`t`{=foo} ![Gate `x`{=foo}](gate.png)\n\n![Gate](./gate.png)\n";
    fs::write(directory.join("source.md"), source).unwrap();
    let source = "`t`{=foo}\n\n![Gate](gate.png)\n\n![Gate](absent.png)\n";
    fs::write(directory.join("absent.md"), source).unwrap();
    let messages = |args: &[&str]| {
        let output = isolated_command(&directory)
            .current_dir(&directory)
            .args(["--verbose", "-o", "out"])
            .args(args)
            .output()
            .unwrap();
        let errors = String::from_utf8(output.stderr).unwrap();
        errors
            .replace("folioforge: info: ", "")
            .replace("Not rendering RawInline (Format \"foo\") ", "raw ")
    };
    let gate = "Loaded gate.png from gate.png\n";
    let same_gate = "Loaded ./gate.png from ./gate.png\n";
    // Both addresses are the same file for docx, and odt reads it twice.
    assert_eq!(
        messages(&["-t", "docx", "source.md"]),
        format!("{gate}raw \"t\"\n")
    );
    assert_eq!(
        messages(&["-t", "odt", "source.md"]),
        format!("{gate}{same_gate}raw \"t\"\n")
    );
    assert_eq!(
        messages(&["-t", "fb2", "source.md"]),
        format!("raw \"t\"\n{same_gate}{gate}")
    );
    // An image in a line of text is not shown on a slide.
    assert_eq!(
        messages(&["-t", "pptx", "source.md"]),
        format!("raw \"t\"\nraw \"x\"\n{}", same_gate.repeat(3))
    );
    assert_eq!(
        messages(&["-t", "docx", "--extract-media=media", "source.md"]),
        format!(
            "{gate}Extracting media/gate.png...\nraw \"t\"\n\
             Loaded media/gate.png from media/gate.png\n"
        )
    );
    assert_eq!(
        messages(&["-t", "html", "--extract-media=media.zip", "source.md"]),
        format!("{gate}Extracting media.zip...\nraw \"t\"\n")
    );
    // What was done before an error is named, too.
    assert_eq!(
        messages(&["-t", "pptx", "absent.md"]),
        format!(
            "raw \"t\"\n{}folioforge: pptx: file 'absent.png' not found in resource path\n",
            gate.repeat(2)
        )
    );
    fs::remove_dir_all(directory).unwrap();
}
