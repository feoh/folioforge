mod common;

use common::temp_path;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const SOURCE: &str = "---\ntitle: Tide *book*\n---\n\n# One\n\ntext^[note] [two](#two)\n\n## Two\n";

fn run(arguments: &[&str], directory: &Path) -> Output {
    run_on(SOURCE, arguments, directory)
}

fn run_on(source: &str, arguments: &[&str], directory: &Path) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_folioforge"))
        .args(["-f", "markdown"])
        .args(arguments)
        .current_dir(directory)
        .env("SOURCE_DATE_EPOCH", "1700000000")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn member(package: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(package)).unwrap();
    std::io::read_to_string(archive.by_name(name).unwrap()).unwrap()
}

#[test]
fn source_date_epoch_makes_books_reproducible() {
    let directory = temp_path("epub-epoch");
    fs::create_dir_all(&directory).unwrap();
    let first = run(&["-t", "epub3"], &directory);
    assert!(first.status.success());
    assert_eq!(first.stdout, run(&["-t", "epub3"], &directory).stdout);
    let opf = member(&first.stdout, "EPUB/content.opf");
    assert!(opf.contains("<meta property=\"dcterms:modified\">2023-11-14T22:13:20Z</meta>"));
    assert!(opf.contains("<dc:title id=\"epub-title-1\">Tide book</dc:title>"));
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn book_options_select_styles_levels_and_directories() {
    let directory = temp_path("epub-options");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("a.css"), "p { color: red }").unwrap();
    let output = run(
        &[
            "-t",
            "epub",
            "--css=a.css",
            "--split-level",
            "2",
            "--epub-subdirectory=OPS",
            "--epub-title-page=false",
        ],
        &directory,
    );
    assert!(output.status.success());
    assert_eq!(
        member(&output.stdout, "OPS/styles/stylesheet1.css"),
        "p { color: red }"
    );
    assert!(member(&output.stdout, "OPS/text/ch002.xhtml").contains("<h2>Two</h2>"));
    assert!(!member(&output.stdout, "OPS/content.opf").contains("title_page"));
    let linked = run(&["-t", "html", "-s", "--css=a.css"], &directory);
    assert!(
        String::from_utf8(linked.stdout)
            .unwrap()
            .contains("\n  <link rel=\"stylesheet\" href=\"a.css\" />\n")
    );
    let unused = run(&["-t", "html", "--css=a.css"], &directory);
    assert!(unused.status.success());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn fonts_are_found_by_pattern_and_may_be_missing() {
    let directory = temp_path("epub-fonts");
    fs::create_dir_all(directory.join("fonts/inner")).unwrap();
    for name in ["fonts/a.ttf", "fonts/inner/b.ttf"] {
        fs::write(directory.join(name), name).unwrap();
    }
    let font = |name: &str, more: &[&str]| {
        let option = format!("--epub-embed-font={name}");
        let arguments = [&["-t", "epub", option.as_str()], more].concat();
        run(&arguments, &directory)
    };
    let output = font("fonts/**/*.ttf", &["--epub-embed-font=gone.ttf"]);
    assert!(output.status.success());
    assert_eq!(member(&output.stdout, "EPUB/fonts/a.ttf"), "fonts/a.ttf");
    let inner = member(&output.stdout, "EPUB/fonts/b.ttf");
    assert_eq!(inner, "fonts/inner/b.ttf");
    let warning = "Could not fetch resource gone.ttf: glob did not match any font files\n";
    let messages = String::from_utf8(output.stderr).unwrap();
    assert_eq!(messages, format!("folioforge: warning: {warning}"));

    for (name, more, status) in [
        ("gone.ttf", &["--fail-if-warnings"][..], 3),
        ("gone.ttf", &["--sandbox"], 1),
        ("fonts", &[], 1),
        ("", &[], 1),
    ] {
        assert_eq!(font(name, more).status.code(), Some(status), "{name:?}");
    }
    let unused = font("gone.ttf", &["-t", "chunkedhtml"]);
    assert!(unused.status.success() && unused.stderr.is_empty());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn chunked_html_becomes_a_directory_unless_its_name_has_an_extension() {
    let directory = temp_path("chunked-html");
    fs::create_dir_all(&directory).unwrap();
    let output = run(&["-t", "chunkedhtml", "-o", "site"], &directory);
    assert!(output.status.success());
    let index = fs::read_to_string(directory.join("site/index.html")).unwrap();
    assert!(index.contains("<h1 class=\"title\">Tide <em>book</em></h1>"));
    assert!(directory.join("site/1-one.html").is_file());
    assert!(directory.join("site/sitemap.json").is_file());
    let again = run(&["-t", "chunkedhtml", "-o", "site"], &directory);
    assert!(!again.status.success(), "an existing directory is kept");
    assert!(
        run(&["-t", "chunkedhtml", "-o", "site.zip"], &directory)
            .status
            .success()
    );
    let archive = fs::read(directory.join("site.zip")).unwrap();
    assert_eq!(member(&archive, "index.html"), index);
    for name in ["site.x", ".site"] {
        assert!(
            run(&["-t", "chunkedhtml", "-o", name], &directory)
                .status
                .success()
        );
        let archive = fs::read(directory.join(name)).unwrap();
        assert_eq!(member(&archive, "index.html"), index, "{name}");
    }
    fs::remove_dir_all(directory).unwrap();
}

#[cfg(unix)]
#[test]
fn images_with_a_colon_or_percent_sign_in_their_name_are_kept() {
    let directory = temp_path("odd-image-names");
    fs::create_dir_all(&directory).unwrap();
    let source = "![a](<photo 1:2.svg>) ![b](12:30.svg) ![c](<C:\\\\it.svg>) ![d](50%.svg)\n";
    for (name, id) in [
        ("photo 1:2.svg", "a"),
        ("12:30.svg", "b"),
        ("C:\\it.svg", "c"),
        ("50%.svg", "d"),
    ] {
        let image = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" id=\"{id}\"/>");
        fs::write(directory.join(name), image).unwrap();
    }
    for writer in ["chunkedhtml", "docx", "epub", "odt"] {
        let output = run_on(source, &["-t", writer], &directory);
        assert!(output.status.success(), "{writer}: {output:?}");
        let archive = zip::ZipArchive::new(std::io::Cursor::new(&output.stdout)).unwrap();
        let images: Vec<_> = archive
            .file_names()
            .filter(|name| name.ends_with(".svg"))
            .map(str::to_owned)
            .collect();
        assert_eq!(images.len(), 4, "{writer}: {images:?}");
        if writer == "chunkedhtml" {
            // The page names this file as the source does.
            assert!(images.contains(&"12:30.svg".to_owned()), "{images:?}");
        }
    }
    fs::remove_dir_all(directory).unwrap();
}

/// Every file below the directory.
#[cfg(unix)]
fn files_below(directory: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() && !path.is_symlink() {
            files.extend(files_below(&path));
        } else {
            files.push(path);
        }
    }
    files.sort();
    files
}

#[cfg(unix)]
#[test]
fn image_addresses_never_leave_the_directory_of_the_document() {
    const SECRET: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" id=\"secret\"/>";
    let outside = temp_path("image-addresses");
    let inside = outside.join("document");
    fs::create_dir_all(inside.join("sub")).unwrap();
    fs::write(outside.join("secret.svg"), SECRET).unwrap();
    fs::write(inside.join("sub/own.svg"), SECRET).unwrap();
    std::os::unix::fs::symlink("../secret.svg", inside.join("link.svg")).unwrap();
    std::os::unix::fs::symlink("..", inside.join("up")).unwrap();
    let absolute = outside.join("secret.svg").to_str().unwrap().to_owned();
    let addresses = [
        // This one is inside and shows that the test can find a copy.
        "sub/own.svg".to_owned(),
        "../secret.svg".to_owned(),
        "sub/../../secret.svg".to_owned(),
        "./../secret.svg".to_owned(),
        "..\\secret.svg".to_owned(),
        "%2e%2e/secret.svg".to_owned(),
        "%2E./secret.svg".to_owned(),
        "..%2fsecret.svg".to_owned(),
        "%2e%2e%2fsecret.svg".to_owned(),
        "%2e%2e%5csecret.svg".to_owned(),
        "%zz/../../secret.svg".to_owned(),
        "sub/%zz/%2e%2e/%2e%2e/%2e%2e/secret.svg".to_owned(),
        "x:../secret.svg".to_owned(),
        "x:/../../secret.svg".to_owned(),
        "C:..\\..\\secret.svg".to_owned(),
        "1:2/../../secret.svg".to_owned(),
        "zz:../secret.svg".to_owned(),
        "file:../secret.svg".to_owned(),
        "file:%2e%2e/secret.svg".to_owned(),
        "link.svg".to_owned(),
        "up/secret.svg".to_owned(),
        format!("file://{absolute}"),
        absolute.replace('/', "%2f"),
        absolute,
    ];
    let before = files_below(&outside);
    for address in &addresses {
        let document = serde_json::json!({
            "pandoc-api-version": [1, 23, 1, 2],
            "meta": {},
            "blocks": [{"t": "Para", "c": [
                {"t": "Image", "c": [["", [], []], [{"t": "Str", "c": "a"}], [address, ""]]}
            ]}],
        })
        .to_string();
        for writer in ["chunkedhtml", "docx", "epub", "odt"] {
            let output = run_on(&document, &["-f", "json", "-t", writer], &inside);
            if !output.status.success() {
                assert!(output.stdout.is_empty(), "{writer} {address}");
                continue;
            }
            let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&output.stdout)).unwrap();
            let mut is_copied = false;
            for index in 0..archive.len() {
                let mut entry = archive.by_index(index).unwrap();
                assert!(entry.enclosed_name().is_some(), "{writer} {address}");
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
                is_copied |= bytes == SECRET.as_bytes();
            }
            assert_eq!(is_copied, address == "sub/own.svg", "{writer} {address}");
        }
        let page = run_on(
            &document,
            &[
                "-f",
                "json",
                "-t",
                "html",
                "--embed-resources",
                "--extract-media=media",
            ],
            &inside,
        );
        let page = String::from_utf8(page.stdout).unwrap();
        assert_eq!(
            page.contains("data:image") || page.contains("<svg"),
            address == "sub/own.svg",
            "{address}: {page}"
        );
        run_on(
            &document,
            &["-f", "json", "-t", "chunkedhtml", "-o", "site"],
            &inside,
        );
        for directory in ["site", "media"] {
            let _ = fs::remove_dir_all(inside.join(directory));
        }
        assert_eq!(files_below(&outside), before, "{address}");
    }
    fs::remove_dir_all(outside).unwrap();
}
