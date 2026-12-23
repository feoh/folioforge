use super::{presentation::Shape, *};
use crate::package::{Package, PackageLimits};
use folio_core::{
    model::{Attr, Inline, Target},
    resource::{ResourceOptions, ResourceQuotas},
};
use std::io::Cursor;

fn context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: ResourceQuotas::default(),
        source: None,
    })
    .unwrap()
}

fn text(content: &str) -> Vec<Inline> {
    vec![Inline::Str(content.to_owned())]
}

fn document(blocks: Vec<Block>) -> Document {
    Document {
        blocks,
        ..Document::empty()
    }
}

fn heading(level: i64, content: &str) -> Block {
    let mut attr = Attr::empty();
    attr.identifier = content.to_owned();
    Block::Header(level, attr, text(content))
}

fn part(package: &[u8], name: &str) -> String {
    let mut package = Package::open(Cursor::new(package), PackageLimits::default()).unwrap();
    String::from_utf8(package.read(name).unwrap()).unwrap()
}

#[test]
fn the_shipped_reference_file_holds_the_embedded_parts() {
    let file = include_bytes!("../../../../../tests/compat/pptx/writer/reference.pptx");
    let from_file = Reference::open(Some(file), &context()).unwrap();
    let embedded = Reference::open(None, &context()).unwrap();
    assert_eq!(from_file.parts, embedded.parts);
}

#[test]
fn headings_above_the_slide_level_get_a_slide_of_their_own() {
    let document = document(vec![
        heading(1, "part"),
        heading(2, "topic"),
        Block::Para(text("body")),
        Block::HorizontalRule,
        Block::Para(text("untitled")),
    ]);
    let slides = build(&document, &FormatOptions::default()).unwrap();
    assert!(matches!(&slides[0].layout, Layout::Section(_)));
    assert!(matches!(&slides[1].layout, Layout::Content(title, _) if !title.is_empty()));
    assert!(matches!(&slides[2].layout, Layout::Content(title, shapes)
        if title.is_empty() && matches!(shapes.as_slice(), [Shape::Text(_)])));
    assert_eq!(slides.len(), 3);
}

#[test]
fn text_and_link_targets_are_escaped() {
    let link = Inline::Link(
        Attr::empty(),
        text("<b> & \"c\""),
        Target {
            url: "https://example.org/?a=1&b=\"<".into(),
            title: String::new(),
        },
    );
    let document = document(vec![Block::Para(vec![link])]);
    let package = encode(&document, &FormatOptions::default(), &mut context()).unwrap();
    let slide = part(&package, "ppt/slides/slide1.xml");
    assert!(slide.contains("<a:t>&lt;b&gt; &amp; &quot;c&quot;</a:t>"));
    let relationships = part(&package, "ppt/slides/_rels/slide1.xml.rels");
    assert!(relationships.contains("?a=1&amp;b=&quot;&lt;\""));
}

#[test]
fn a_missing_image_is_an_error() {
    let image = Inline::Image(
        Attr::empty(),
        Vec::new(),
        Target {
            url: "absent.png".into(),
            title: String::new(),
        },
    );
    let document = document(vec![Block::Para(vec![image])]);
    let error = encode(&document, &FormatOptions::default(), &mut context()).unwrap_err();
    assert!(error.contains("absent.png"), "{error}");
}

#[test]
fn layouts_that_a_reference_document_lacks_are_added() {
    let file = include_bytes!("../../../../../tests/compat/pptx/writer/reference.pptx");
    let mut package = Package::open(Cursor::new(file), PackageLimits::default()).unwrap();
    let names: Vec<String> = package.names().map(str::to_owned).collect();
    let mut parts = BTreeMap::new();
    for name in names {
        let bytes = package.read(&name).unwrap();
        let bytes = if name.ends_with("slideLayout5.xml") {
            String::from_utf8(bytes)
                .unwrap()
                .replace("\"Comparison\"", "\"Something Else\"")
                .into_bytes()
        } else {
            bytes
        };
        parts.insert(name, bytes);
    }
    let changed = write_deterministic(&parts).unwrap();
    let reference = Reference::open(Some(&changed), &context()).unwrap();
    let layout = reference.layout("Comparison").unwrap();
    assert_eq!(layout.file, "slideLayout12.xml");
    let master = &reference.parts["ppt/slideMasters/slideMaster1.xml"];
    assert!(String::from_utf8_lossy(master).contains("r:id=\"rId13\""));
}

#[test]
fn a_reference_file_of_another_kind_is_rejected() {
    let docx = include_bytes!("../../../../../tests/compat/docx/writer/reference.docx");
    assert!(Reference::open(Some(docx), &context()).is_err());
    assert!(Reference::open(Some(b"nothing"), &context()).is_err());
}
