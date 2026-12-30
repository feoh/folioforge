use super::{presentation::Shape, *};
use crate::package::{Package, PackageLimits};
use folio_core::{
    model::{Attr, Block, Inline, Target},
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
fn reference_relationship_offsets_do_not_wrap() {
    assert_eq!(relationship_offset(3, 2), Ok(5));
    assert_eq!(relationship_offset(usize::MAX - 1, 1), Ok(usize::MAX));
    assert!(relationship_offset(usize::MAX, 1).is_err());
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
    let mut document = document(vec![
        heading(1, "part"),
        heading(2, "topic"),
        Block::Para(text("body")),
        Block::HorizontalRule,
        Block::Para(text("untitled")),
    ]);
    let slides = build(&mut document, &FormatOptions::default()).unwrap();
    assert!(matches!(&slides[0].layout, Layout::Section(_)));
    assert!(matches!(&slides[1].layout, Layout::Content(title, _) if !title.is_empty()));
    assert!(matches!(&slides[2].layout, Layout::Content(title, shapes)
        if title.is_empty() && matches!(shapes.as_slice(), [Shape::Text(_)])));
    assert_eq!(slides.len(), 3);
}

fn encode_plainly(document: Document) -> Result<Vec<u8>, String> {
    let reference = Reference::open(None, &context()).unwrap();
    let options = FormatOptions::default();
    encode(document, reference, &options, &mut context())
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
    let package = encode_plainly(document).unwrap();
    let slide = part(&package, "ppt/slides/slide1.xml");
    assert!(slide.contains("<a:t>&lt;b&gt; &amp; &quot;c&quot;</a:t>"));
    let relationships = part(&package, "ppt/slides/_rels/slide1.xml.rels");
    assert!(relationships.contains("?a=1&amp;b=&quot;&lt;\""));
}

#[test]
fn the_address_of_a_missing_picture_decides_the_failure() {
    let failure = |source: &str| {
        let message = format!("file '{source}{NOT_FOUND}");
        let source = missing_picture(&message).expect("names the picture");
        let error = FormatError::missing_resource(FORMAT, source);
        (error.resource_missing, error.fetch_failed)
    };
    for source in ["missing.png", "file:missing.png"] {
        assert_eq!(failure(source), (true, false), "{source}");
    }
    // A path with a drive is absolute on Windows and a plain name elsewhere.
    assert_eq!(failure("C:/missing.png"), (!cfg!(windows), false));
    for source in ["/de", "file:///de", "file://server/share.png"] {
        assert_eq!(failure(source), (false, false), "{source}");
    }
    for source in ["xfile:///de", "http://127.0.0.1:9/x.png", "ab:x"] {
        assert_eq!(failure(source), (false, true), "{source}");
    }
    assert_eq!(missing_picture("could not read image"), None);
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
    let error = encode_plainly(document).unwrap_err();
    assert!(error.contains("absent.png"), "{error}");
}

#[test]
fn a_layout_without_a_known_name_gives_way_to_the_default_one() {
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
    // Pandoc puts its own file where the default document has it.
    assert_eq!(layout.file, "slideLayout5.xml");
    assert!(
        !reference
            .parts
            .contains_key("ppt/slideLayouts/slideLayout12.xml")
    );
    let master = &reference.parts["ppt/slideMasters/slideMaster1.xml"];
    assert!(!String::from_utf8_lossy(master).contains("r:id=\"rId13\""));
}

#[test]
fn a_reference_file_of_another_kind_supplies_no_layouts() {
    let docx = include_bytes!("../../../../../tests/compat/docx/writer/reference.docx");
    let reference = Reference::open(Some(docx), &context()).unwrap();
    assert_eq!(reference.missing_layouts, reference::LAYOUT_NAMES);
    assert!(Reference::open(Some(b"nothing"), &context()).is_err());
}

#[test]
fn layouts_that_a_reference_document_lacks_come_from_the_default_one() {
    let file = include_bytes!("../../../../../tests/compat/pptx/writer/reference.pptx");
    let mut package = Package::open(Cursor::new(&file[..]), PackageLimits::default()).unwrap();
    let names: Vec<_> = package.names().map(str::to_owned).collect();
    let mut parts: BTreeMap<_, _> = names
        .into_iter()
        .map(|name| {
            let content = package.read(&name).unwrap();
            (name, content)
        })
        .collect();
    let content = "ppt/slideLayouts/slideLayout2.xml";
    let renamed = String::from_utf8(parts[content].clone())
        .unwrap()
        .replace("Title and Content", "Titel und Inhalt");
    parts.insert(content.to_owned(), renamed.into_bytes());
    let relationships = "ppt/slideMasters/_rels/slideMaster1.xml.rels";
    let without_blank = String::from_utf8(parts[relationships].clone())
        .unwrap()
        .replace("slideLayout7.xml", "slideLayout2.xml");
    parts.insert(relationships.to_owned(), without_blank.into_bytes());
    parts.remove("ppt/slideLayouts/slideLayout7.xml");

    let file = write_deterministic(&parts).unwrap();
    let reference = Reference::open(Some(&file), &context()).unwrap();
    assert_eq!(reference.missing_layouts, ["Title and Content", "Blank"]);
    assert_eq!(
        reference.layout("Title and Content").unwrap().file,
        "slideLayout2.xml"
    );
    // The master now relates to the layout it did not know.
    let master = String::from_utf8(reference.parts[relationships].clone()).unwrap();
    assert_eq!(master.matches("slideLayout7.xml").count(), 1);
}
