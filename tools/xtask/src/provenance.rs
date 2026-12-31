//! A check that no shipped data file is an unnamed copy of one of Pandoc's.
#![cfg(test)]

use super::ROOT;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The digest without ASCII white space, as in `pandoc-data-files.json`.
fn digest_of_text(bytes: &[u8]) -> String {
    let text = bytes
        .iter()
        .copied()
        .filter(|byte| !matches!(byte, b' ' | b'\t'..=b'\r'))
        .collect::<Vec<_>>();
    digest(&text)
}

/// Every file below DIRECTORY that is neither Rust source nor test data.
fn data_files(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if !path.ends_with("tests") && !path.ends_with("target") {
                data_files(&path, found);
            }
        } else if path.extension().is_none_or(|extension| extension != "rs") {
            found.push(path);
        }
    }
}

/// The Pandoc data file that BYTES copy, unless NOTICES has their SHA-256.
fn unnamed_copy<'a>(
    bytes: &[u8],
    pandoc: &'a BTreeMap<String, String>,
    notices: &str,
) -> Option<&'a str> {
    let original = pandoc.get(&digest_of_text(bytes))?;
    (!notices.contains(&digest(bytes))).then_some(original)
}

fn pandoc_files() -> BTreeMap<String, String> {
    let list: Value =
        serde_json::from_str(include_str!("../../../compat/3.14/pandoc-data-files.json")).unwrap();
    list["files"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, digest)| (digest.as_str().unwrap().to_owned(), name.clone()))
        .collect()
}

#[test]
fn shipped_copies_of_pandoc_files_are_named_in_the_notices() {
    let root = Path::new(ROOT).join("../..");
    let read = |path: &str| fs::read_to_string(root.join(path)).unwrap();
    let notices = read("LICENSES.md") + &read("crates/folio-formats/templates/README.md");
    let pandoc = pandoc_files();
    let mut files = Vec::new();
    data_files(&root.join("crates"), &mut files);
    let mut copies = 0;
    let mut unnamed = Vec::new();
    for file in &files {
        let bytes = fs::read(file).unwrap();
        copies += usize::from(pandoc.contains_key(&digest_of_text(&bytes)));
        if let Some(original) = unnamed_copy(&bytes, &pandoc, &notices) {
            unnamed.push(format!("{} is Pandoc's {original}", file.display()));
        }
    }
    assert!(
        copies > 50,
        "only {copies} copies found: is the list intact?"
    );
    assert!(unnamed.is_empty(), "not in LICENSES.md: {unnamed:#?}");
}

#[test]
fn a_copy_without_a_notice_is_found() {
    let css = include_bytes!("../../../crates/folio-formats/reference/epub.css");
    let pandoc = pandoc_files();
    assert_eq!(unnamed_copy(css, &pandoc, ""), Some("epub.css"));
    let respaced = [b"\n ".as_slice(), css].concat();
    assert_eq!(unnamed_copy(&respaced, &pandoc, ""), Some("epub.css"));
    assert_eq!(unnamed_copy(css, &pandoc, &digest(css)), None);
    assert_eq!(unnamed_copy(b"our own", &pandoc, ""), None);
}
