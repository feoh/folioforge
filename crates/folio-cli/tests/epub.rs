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
