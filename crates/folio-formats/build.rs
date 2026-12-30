//! Packs the syntax definitions of `data/syntax` into one archive, which the
//! library embeds, and lists the languages in it.

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const DEFINITIONS: &str = "data/syntax";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={DEFINITIONS}");
    let mut paths = fs::read_dir(DEFINITIONS)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    paths.retain(|path| path.extension().is_some_and(|extension| extension == "xml"));
    paths.sort();

    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(9));
    let mut languages = String::from("&[\n");
    let mut extensions = String::from("&[\n");
    for path in &paths {
        let source = fs::read_to_string(path)?;
        let stem = file_stem(path)?;
        let element = language_element(&source).ok_or_else(|| format!("{stem}: no language"))?;
        let name =
            attribute(&element, "name").ok_or_else(|| format!("{stem}: no language name"))?;
        for pattern in attribute(&element, "extensions").unwrap_or("").split(';') {
            // Pandoc compares only the last extension of a file name.
            if let Some(end) = pattern.trim().strip_prefix('*')
                && !end.contains(['*', '?'])
            {
                writeln!(extensions, "    ({end:?}, {name:?}),")?;
            }
        }
        writeln!(languages, "    ({name:?}, {stem:?}),")?;
        archive.start_file(format!("{stem}.xml"), options)?;
        archive.write_all(source.as_bytes())?;
    }
    languages.push(']');
    extensions.push(']');

    let output = PathBuf::from(std::env::var("OUT_DIR")?);
    fs::write(
        output.join("syntax_definitions.zip"),
        archive.finish()?.into_inner(),
    )?;
    fs::write(output.join("syntax_definitions.rs"), languages)?;
    fs::write(output.join("syntax_extensions.rs"), extensions)?;
    Ok(())
}

fn file_stem(path: &Path) -> Result<&str, String> {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(|| format!("{}: the file name is not text", path.display()))
}

/// The start of the `language` element, which comments mention as well.
fn language_element(source: &str) -> Option<String> {
    let mut rest = source;
    let mut markup = String::new();
    while let Some((before, comment)) = rest.split_once("<!--") {
        markup.push_str(before);
        rest = comment.split_once("-->")?.1;
    }
    markup.push_str(rest);
    let element = markup.split_once("<language")?.1;
    element.split_once('>').map(|(start, _)| start.to_owned())
}

fn attribute<'a>(element: &'a str, name: &str) -> Option<&'a str> {
    let (_, value) = element.split_once(&format!("{name}=\""))?;
    value.split_once('"').map(|(value, _)| value)
}
