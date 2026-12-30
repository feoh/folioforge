//! Behavior of the `odt`, `fodt` and `opendocument` writers. Expected markup was
//! observed with pinned Pandoc 3.14; whole documents are compared against it by
//! the cases in `compat/3.14/cases`.
use folio_core::{
    model::*,
    resource::{ConversionContext, ResourceOptions, ResourceQuotas},
};
use folio_formats::{
    odt::OdtWriter,
    opendocument::{FodtWriter, OpenDocumentReader, OpenDocumentWriter},
    registry::{BufferedOutput, FormatError, FormatOptions, Reader, Writer},
};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
};
use zip::{CompressionMethod, ZipArchive};

const PNG_2X3: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC56t6BAAAAEElEQVR4nGP4z8DwHwrRGACefAv15H/GNAAAAABJRU5ErkJggg==";

fn context(quotas: ResourceQuotas) -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::current_dir().unwrap(),
        allowed_roots: vec![],
        search_paths: vec![],
        quotas,
        source: None,
    })
    .unwrap()
}

fn document(blocks: Vec<Block>) -> Document {
    Document {
        blocks,
        ..Document::empty()
    }
}

fn word(text: &str) -> Inline {
    Inline::Str(text.into())
}

fn image(url: String, size: &[(&str, &str)]) -> Inline {
    Inline::Image(
        Attr {
            key_values: size
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            ..Attr::empty()
        },
        vec![word("alt")],
        Target {
            url,
            title: String::new(),
        },
    )
}

fn write(
    writer: &dyn Writer,
    document: &Document,
    options: &FormatOptions,
) -> Result<Vec<u8>, FormatError> {
    let mut output = BufferedOutput::default();
    writer.write(
        document,
        options,
        &mut context(ResourceQuotas::default()),
        &mut output,
    )?;
    Ok(output.main)
}

fn text(document: &Document) -> String {
    String::from_utf8(write(&OpenDocumentWriter, document, &FormatOptions::default()).unwrap())
        .unwrap()
}

fn members(package: Vec<u8>) -> BTreeMap<String, Vec<u8>> {
    let mut archive = ZipArchive::new(Cursor::new(package)).unwrap();
    let first = archive.by_index(0).unwrap();
    assert_eq!(first.name(), "mimetype");
    assert_eq!(first.compression(), CompressionMethod::Stored);
    drop(first);
    (0..archive.len())
        .map(|index| {
            let mut member = archive.by_index(index).unwrap();
            let mut bytes = Vec::new();
            member.read_to_end(&mut bytes).unwrap();
            (member.name().to_owned(), bytes)
        })
        .collect()
}

fn member(members: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(members[name].clone()).unwrap()
}

#[test]
fn paragraph_styles_follow_context() {
    let list = Block::BulletList(vec![
        vec![Block::Plain(vec![word("a")])],
        vec![Block::BlockQuote(vec![Block::Para(vec![word("q")])])],
    ]);
    let output = text(&document(vec![
        Block::Para(vec![word("one")]),
        list,
        Block::Para(vec![word("two")]),
        Block::Para(vec![word("three")]),
        Block::BlockQuote(vec![Block::BlockQuote(vec![Block::Para(vec![word(
            "deep",
        )])])]),
    ]));
    assert_eq!(
        output,
        "<text:p text:style-name=\"Text_20_body\">one</text:p>\n\
         <text:list text:style-name=\"List_20_1\">\n\
         \x20 <text:list-item>\n\
         \x20   <text:p text:style-name=\"List_20_Bullet_20_Tight\">a</text:p>\n\
         \x20 </text:list-item>\n\
         \x20 <text:list-item>\n\
         \x20   <text:p text:style-name=\"Quotations\">q</text:p>\n\
         \x20 </text:list-item>\n\
         </text:list>\n\
         <text:p text:style-name=\"First_20_paragraph\">two</text:p>\n\
         <text:p text:style-name=\"Text_20_body\">three</text:p>\n\
         <text:p text:style-name=\"P1\">deep</text:p>\n"
    );
}

#[test]
fn combined_formatting_uses_one_automatic_style_per_combination() {
    let both = |text: &str| Inline::Emph(vec![Inline::Strong(vec![word(text)])]);
    let document = document(vec![Block::Para(vec![
        both("a"),
        Inline::Strong(vec![Inline::Emph(vec![word("b")])]),
        Inline::Emph(vec![word("c")]),
    ])]);
    assert_eq!(
        text(&document),
        "<text:p text:style-name=\"Text_20_body\"><text:span text:style-name=\"T1\">a</text:span><text:span text:style-name=\"T1\">b</text:span><text:span text:style-name=\"Emphasis\">c</text:span></text:p>\n"
    );
    let options = FormatOptions {
        standalone: true,
        ..FormatOptions::default()
    };
    let standalone =
        String::from_utf8(write(&OpenDocumentWriter, &document, &options).unwrap()).unwrap();
    assert!(standalone.contains(
        "<style:style style:name=\"T1\" style:family=\"text\"><style:text-properties fo:font-style=\"italic\" fo:font-weight=\"bold\""
    ));
    assert!(!standalone.contains("style:name=\"T2\""));
}

#[test]
fn special_characters_and_spaces_are_escaped() {
    let output = text(&document(vec![
        Block::Para(vec![
            word("a<b & \"c\"\u{1}"),
            Inline::Code(Attr::empty(), "x  y".into()),
        ]),
        Block::CodeBlock(Attr::empty(), "first\n  second\t<\n".into()),
        Block::Para(vec![Inline::Link(
            Attr::empty(),
            vec![word("l")],
            Target {
                url: "u?a&b\"".into(),
                title: "<t>".into(),
            },
        )]),
    ]));
    assert!(output.contains(">a&lt;b &amp; &quot;c&quot;<"));
    assert!(output.contains(">x <text:s text:c=\"1\" />y<"));
    assert!(output.contains("><text:s text:c=\"2\" />second<text:tab />&lt;</text:p>"));
    assert!(output.contains("xlink:href=\"u?a&amp;b&quot;\" office:name=\"&lt;t&gt;\""));
}

#[test]
fn package_holds_images_formulas_and_metadata() {
    let mut document = document(vec![Block::Para(vec![
        image(format!("data:image/png;base64,{PNG_2X3}"), &[]),
        image(
            format!("data:image/png;base64,{PNG_2X3}"),
            &[("width", "10pt")],
        ),
        Inline::Math(MathType::InlineMath, "x^2".into()),
        image("missing.png".into(), &[]),
    ])]);
    document
        .metadata
        .insert("title".into(), MetaValue::Inlines(vec![word("T&C")]));
    document
        .metadata
        .insert("custom".into(), MetaValue::Bool(true));
    let members = members(write(&OdtWriter, &document, &FormatOptions::default()).unwrap());
    let content = member(&members, "content.xml");
    assert!(content.contains("<text:p text:style-name=\"Title\">T&amp;C</text:p>"));
    assert!(content.contains(
        "svg:width=\"2.0pt\" svg:height=\"3.0pt\"><draw:image xlink:href=\"Pictures/0.png\""
    ));
    assert!(content.contains("svg:width=\"0.13889in\" svg:height=\"0.20833333333333334in\"><draw:image xlink:href=\"Pictures/1.png\""));
    assert!(content.contains("<draw:object xlink:href=\"Formula-2/\""));
    assert!(content.contains("<text:span text:style-name=\"Emphasis\">alt</text:span>"));
    assert!(members.contains_key("Pictures/0.png"));
    assert!(
        member(&members, "Formula-2/content.xml").contains(
            "<msup><mi>x</mi><mn>2</mn></msup><annotation encoding=\"StarMath 5.0\">x^2\n"
        )
    );
    let manifest = member(&members, "META-INF/manifest.xml");
    for path in [
        "content.xml",
        "Pictures/1.png",
        "Formula-2/content.xml",
        "manifest.rdf",
    ] {
        assert!(
            manifest.contains(&format!("manifest:full-path=\"{path}\"")),
            "{path}"
        );
    }
    let meta = member(&members, "meta.xml");
    assert!(meta.contains("<dc:title>T&amp;C</dc:title>"));
    assert!(meta.contains(
        "<meta:user-defined meta:name=\"custom\" meta:value-type=\"string\">True</meta:user-defined>"
    ));
}

#[test]
fn display_math_gets_its_own_paragraph_in_packages_only() {
    let document = document(vec![Block::Para(vec![
        word("a"),
        Inline::Space,
        Inline::Math(MathType::DisplayMath, "y".into()),
        Inline::Space,
        word("b"),
    ])]);
    let members = members(write(&OdtWriter, &document, &FormatOptions::default()).unwrap());
    let content = member(&members, "content.xml");
    assert!(content.contains("<text:p text:style-name=\"Text_20_body\">a</text:p>\n<text:p text:style-name=\"Text_20_body\"><draw:frame draw:style-name=\"fr2\" text:anchor-type=\"paragraph\">"));
    assert_eq!(text(&document).matches("<text:p ").count(), 1);
}

#[test]
fn reference_document_supplies_styles_and_extra_members() {
    let options = FormatOptions {
        reference_doc: Some(
            include_bytes!("compat/odt/writer/reference-doc/reference-a.odt").to_vec(),
        ),
        ..FormatOptions::default()
    };
    let document = document(vec![Block::Para(vec![word("x")])]);
    let members = members(write(&OdtWriter, &document, &options).unwrap());
    let styles = member(&members, "styles.xml");
    assert!(styles.contains("custom:mark=\"selected\" />"));
    assert!(styles.contains("<text:p>Reference header</text:p>"));
    assert!(styles.contains("style:name=\"KeywordTok\""));
    // Nothing is mixed in from the bundled style sheet.
    assert!(!styles.contains("Text_20_body"));
    assert!(!members.contains_key("manifest.rdf"));

    let invalid = FormatOptions {
        reference_doc: Some(b"not a package".to_vec()),
        ..FormatOptions::default()
    };
    let error = write(&OdtWriter, &document, &invalid).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Could not parse reference-doc: invalid ZIP")
    );
    assert_eq!(error.engine_status, Some(64));
}

#[test]
fn bundled_styles_define_every_style_name_the_writer_uses() {
    let styles = include_str!("../reference/odt-styles.xml");
    let used = include_str!("../src/opendocument/content.rs")
        .split('"')
        .chain(include_str!("../src/opendocument/standalone.rs").split('"'))
        .filter(|name| name.contains("_20_") && !name.contains(['{', '<', ' ']))
        .chain([
            "Quotations",
            "Footnote",
            "Emphasis",
            "Highlighted",
            "Title",
            "Abstract",
        ]);
    for name in used {
        let name = name.trim_end_matches('\\');
        if name.starts_with("_20_") {
            continue;
        }
        assert!(
            styles.contains(&format!("style:name=\"{name}\"")),
            "undefined style {name}"
        );
    }
}

#[test]
fn flat_document_embeds_images_and_reads_back() {
    let source = document(vec![
        Block::Header(1, Attr::empty(), vec![word("Head")]),
        Block::Para(vec![
            word("see"),
            Inline::Space,
            image(format!("data:image/png;base64,{PNG_2X3}"), &[]),
        ]),
    ]);
    let output = write(&FodtWriter, &source, &FormatOptions::default()).unwrap();
    let xml = std::str::from_utf8(&output).unwrap();
    let start = xml.find("<office:document ").unwrap();
    let end = start + xml[start..].find('>').unwrap() + 1;
    assert!(xml[start..end].contains("office:version=\"1.3\""));
    assert!(xml.contains("<draw:image draw:mime-type=\"image/png\"><office:binary-data>"));
    let encoded = xml.split("<office:binary-data>").nth(1).unwrap();
    assert_eq!(encoded.lines().next().unwrap().len(), 76);
    let read = OpenDocumentReader
        .read(
            &output,
            &FormatOptions::default(),
            &mut context(ResourceQuotas::default()),
        )
        .unwrap();
    assert_eq!(read.media.len(), 1);
    assert!(matches!(read.blocks[0], Block::Header(1, _, _)));
}

#[test]
fn oversized_embedded_images_are_rejected() {
    let source = document(vec![Block::Para(vec![image(
        format!("data:image/png;base64,{PNG_2X3}"),
        &[],
    )])]);
    let quotas = ResourceQuotas {
        max_resource_bytes: 1,
        ..ResourceQuotas::default()
    };
    let mut output = BufferedOutput::default();
    let result = FodtWriter.write(
        &source,
        &FormatOptions::default(),
        &mut context(quotas),
        &mut output,
    );
    assert!(result.is_err());
}
