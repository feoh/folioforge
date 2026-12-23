//! Wiki and forum formats against pinned Pandoc 3.14 output in
//! `tests/compat/wiki`.
use folio_core::model::Document;
use folio_formats::registry::{
    BufferedOutput, Direction, ExtensionOverride, FormatOptions, FormatRegistry,
};
use folio_formats::{ConversionContext, ResourceOptions};
use std::path::{Path, PathBuf};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compat/wiki");

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: PathBuf::from("."),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

/// Split `mediawiki+smart` into the format and its options.
fn format_options(specification: &str) -> (&str, FormatOptions) {
    let mut parts = specification.split('+');
    let format = parts.next().unwrap();
    let extensions = parts
        .map(|name| ExtensionOverride {
            name: name.to_owned(),
            enabled: true,
        })
        .collect();
    let options = FormatOptions {
        extensions,
        ..FormatOptions::default()
    };
    (format, options)
}

fn read(specification: &str, source: &[u8]) -> Document {
    let registry = FormatRegistry::builtins();
    let (format, options) = format_options(specification);
    registry
        .validate_options(Direction::Input, format, &options)
        .unwrap();
    registry
        .reader(format)
        .unwrap()
        .read(source, &options, &mut context())
        .unwrap_or_else(|error| panic!("{specification}: {}", error.message))
}

fn write(specification: &str, document: &Document) -> String {
    let registry = FormatRegistry::builtins();
    let (format, options) = format_options(specification);
    registry
        .validate_options(Direction::Output, format, &options)
        .unwrap();
    let mut output = BufferedOutput::default();
    registry
        .writer(format)
        .unwrap()
        .write(document, &options, &mut context(), &mut output)
        .unwrap();
    String::from_utf8(output.main).unwrap()
}

fn file_names(directory: &str) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(Path::new(FIXTURES).join(directory))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

#[test]
fn readers_match_the_reference() {
    let mut checked = 0;
    for name in file_names("reader") {
        let Some(case) = name.strip_suffix(".expected.json") else {
            continue;
        };
        let (_, specification) = case.split_once('.').unwrap();
        let input = case.split('+').next().unwrap();
        let document = read(specification, &fixture(&format!("reader/{input}")));
        let expected = folio_formats::json::decode(&fixture(&format!("reader/{name}"))).unwrap();
        assert_eq!(document, expected, "{name}");
        checked += 1;
    }
    assert_eq!(checked, 12);
}

#[test]
fn writers_match_the_reference() {
    let names = file_names("writer/expected");
    assert_eq!(names.len(), 46);
    for name in names {
        let (document, writer) = name.split_once('.').unwrap();
        let source = fixture(&format!("writer/{document}.json"));
        let document = folio_formats::json::decode(&source).unwrap();
        let expected = String::from_utf8(fixture(&format!("writer/expected/{name}"))).unwrap();
        assert_eq!(write(writer, &document), expected, "{name}");
    }
}

#[test]
fn mediawiki_attributes_are_escaped_even_where_the_reference_does_not() {
    let source = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[
        {"t":"Header","c":[1,["a\"><script>",[],[]],[{"t":"Str","c":"T"}]]},
        {"t":"CodeBlock","c":[["",["x\"><script>"],[]],"y"]}]}"#;
    let output = write("mediawiki", &folio_formats::json::decode(source).unwrap());
    assert_eq!(
        output,
        "<span id=\"a&quot;&gt;&lt;script&gt;\"></span>\n= T =\n\n\
         <pre class=\"x&quot;&gt;&lt;script&gt;\">y</pre>\n"
    );
}

#[test]
fn dokuwiki_keeps_raw_html_only_with_its_extension() {
    let source = br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[
        {"t":"Para","c":[{"t":"Str","c":"a"},{"t":"RawInline","c":["html","<b>"]}]},
        {"t":"RawBlock","c":["html","<hr>"]}]}"#;
    let document = folio_formats::json::decode(source).unwrap();
    assert_eq!(write("dokuwiki", &document), "a\n\n");
    assert_eq!(
        write("dokuwiki+raw_html", &document),
        "a<html><b></html>\n\n<HTML>\n<hr>\n</HTML>\n"
    );
}

#[test]
fn writers_survive_deep_nesting() {
    let mut blocks = Vec::new();
    for _ in 0..500 {
        blocks = vec![folio_core::model::Block::BulletList(vec![blocks])];
    }
    let mut document = Document::empty();
    document.blocks = blocks;
    for writer in [
        "mediawiki",
        "dokuwiki",
        "zimwiki",
        "xwiki",
        "jira",
        "bbcode",
    ] {
        assert!(!write(writer, &document).is_empty(), "{writer}");
    }
}
