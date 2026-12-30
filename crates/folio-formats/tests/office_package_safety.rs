//! Office packages that try to do harm, as input and as reference documents.
use folio_core::{
    model::{Block, Document, Inline},
    resource::{ConversionContext, ResourceOptions},
};
use folio_formats::{
    package::write_deterministic,
    registry::{BufferedOutput, FormatOptions, FormatRegistry},
};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read, Write},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

type Members = BTreeMap<String, Vec<u8>>;

/// An intact file, the format that reads it, the writers that take it as a
/// reference document, and a part that both of them read.
const PACKAGES: [(&[u8], &str, &[&str], &str); 3] = [
    (
        include_bytes!("../../../tests/compat/docx/writer/reference.docx"),
        "docx",
        &["docx"],
        "word/styles.xml",
    ),
    (
        include_bytes!("compat/odf/writer/styles.odt"),
        "odt",
        &["odt", "fodt"],
        "styles.xml",
    ),
    (
        include_bytes!("../../../tests/compat/pptx/writer/reference.pptx"),
        "pptx",
        &["pptx"],
        "ppt/presentation.xml",
    ),
];

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap()
}

fn members(package: &[u8]) -> Members {
    let mut archive = ZipArchive::new(Cursor::new(package)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut file = archive.by_index(index).unwrap();
            let mut content = Vec::new();
            file.read_to_end(&mut content).unwrap();
            (file.name().to_owned(), content)
        })
        .collect()
}

fn read(format: &str, package: &[u8]) -> Result<Document, String> {
    let registry = FormatRegistry::builtins();
    let reader = registry.reader(format).unwrap();
    reader
        .read(package, &FormatOptions::default(), &mut context())
        .map_err(|error| error.to_string())
}

fn write(format: &str, reference: &[u8]) -> Result<Vec<u8>, String> {
    let options = FormatOptions {
        reference_doc: Some(reference.to_vec()),
        ..FormatOptions::default()
    };
    let document = Document {
        blocks: vec![Block::Para(vec![Inline::Str("text".into())])],
        ..Document::empty()
    };
    let mut output = BufferedOutput::default();
    let registry = FormatRegistry::builtins();
    let writer = registry.writer(format).unwrap();
    writer
        .write(&document, &options, &mut context(), &mut output)
        .map(|()| output.main)
        .map_err(|error| error.to_string())
}

/// Change the intact packages and expect an error that says why, both when
/// reading them and when they are reference documents.
fn assert_rejected(expected: &[&str], change: impl Fn(&mut Members, &str)) {
    for (package, format, writers, part) in PACKAGES {
        read(format, package).unwrap();
        let mut changed = members(package);
        change(&mut changed, part);
        assert_package_rejected(expected, format, writers, &packed(&changed));
    }
}

fn assert_package_rejected(expected: &[&str], format: &str, writers: &[&str], package: &[u8]) {
    let explains = |error: &str| expected.iter().any(|text| error.contains(text));
    let error = read(format, package).unwrap_err();
    assert!(explains(&error), "{format} input: {error}");
    for writer in writers {
        let error = write(writer, package).unwrap_err();
        assert!(explains(&error), "{writer} reference: {error}");
        // A package that cannot be parsed is named as Pandoc names it.
        let is_named = ["reference document: ", "Could not parse reference-doc: "]
            .iter()
            .any(|name| error.contains(name));
        assert!(is_named, "{writer}: {error}");
    }
}

fn packed(members: &Members) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in members {
        let options = SimpleFileOptions::default();
        archive.start_file(name.as_str(), options).unwrap();
        archive.write_all(content).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

/// Put text at the start of a part's root element.
fn insert(members: &mut Members, part: &str, prologue: &str, text: &str) {
    let source = String::from_utf8(members[part].clone()).unwrap();
    let start = source.find("?>").map_or(0, |index| index + 2);
    let root = start + source[start..].find('>').unwrap() + 1;
    let changed = format!(
        "{prologue}{}{text}{}",
        &source[start..root],
        &source[root..]
    );
    members.insert(part.to_owned(), changed.into_bytes());
}

#[test]
fn compressed_parts_that_expand_too_far_are_rejected() {
    assert_rejected(
        &["compression ratio limit", "member bytes limit"],
        |members, part| insert(members, part, "", &" ".repeat(70 * 1024 * 1024)),
    );
}

#[test]
fn entities_are_never_declared() {
    let bomb = "<!DOCTYPE x [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]>";
    let file = "<!DOCTYPE x [<!ENTITY b SYSTEM \"file:///etc/passwd\">]>";
    for prologue in [bomb, file] {
        assert_rejected(&["DOCTYPE"], |members, part| {
            insert(members, part, prologue, "&b;");
        });
    }
    assert_rejected(&["entity"], |members, part| {
        insert(members, part, "", "&undeclared;");
    });
}

#[test]
fn elements_nested_too_deeply_are_rejected() {
    let nested = "<z>".repeat(5_000) + &"</z>".repeat(5_000);
    assert_rejected(
        &["depth limit", "nesting exceeds", "exceeds 512"],
        |members, part| {
            insert(members, part, "", &nested);
        },
    );
}

#[test]
fn members_that_leave_the_package_are_rejected() {
    for name in [
        "../../evil.xml",
        "/evil.xml",
        "..\\evil.xml",
        "word/../../evil.xml",
    ] {
        assert_rejected(&["unsafe package member name"], |members, _| {
            members.insert(name.to_owned(), b"evil".to_vec());
        });
    }
}

#[test]
fn pictures_outside_a_docx_package_are_not_looked_for() {
    let (package, format, ..) = PACKAGES[0];
    for target in [
        "file:///etc/passwd",
        "/etc/passwd",
        "../../../etc/passwd",
        "http://127.0.0.1/x",
    ] {
        for mode in ["", " TargetMode=\"External\""] {
            let mut changed = members(package);
            let relationships = "word/_rels/document.xml.rels";
            let source = String::from_utf8(changed[relationships].clone()).unwrap();
            let kind = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
            let entry = format!(
                "<Relationship Id=\"rId90\" Type=\"{kind}\" Target=\"{target}\"{mode}/></Relationships>"
            );
            changed.insert(
                relationships.to_owned(),
                source.replace("</Relationships>", &entry).into_bytes(),
            );
            let drawing = r#"<w:p><w:r><w:drawing xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><a:blip r:embed="rId90"/></w:drawing></w:r><w:r><w:t>shown</w:t></w:r></w:p>"#;
            let source = String::from_utf8(changed["word/document.xml"].clone()).unwrap();
            changed.insert(
                "word/document.xml".to_owned(),
                source
                    .replace("<w:body>", &format!("<w:body>{drawing}"))
                    .into_bytes(),
            );
            let document = read(format, &write_deterministic(&changed).unwrap()).unwrap();
            assert_eq!(
                document.blocks[0],
                Block::Para(vec![Inline::Str("shown".into())]),
                "{target}{mode}"
            );
        }
    }
}
