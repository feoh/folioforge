//! Archives whose parts hold more than a document of their size warrants.
use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
use folio_formats::package::write_deterministic;
use folio_formats::registry::{FormatOptions, FormatRegistry};
use std::collections::BTreeMap;

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn read(format: &str, parts: &[(&str, String)], max_nodes: usize) -> Result<(), String> {
    let members: BTreeMap<_, _> = parts
        .iter()
        .map(|(name, text)| ((*name).to_owned(), text.clone().into_bytes()))
        .collect();
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: ResourceQuotas {
            max_nodes,
            ..ResourceQuotas::default()
        },
        source: None,
    })
    .unwrap();
    FormatRegistry::builtins()
        .reader(format)
        .unwrap()
        .read(
            &write_deterministic(&members).unwrap(),
            &FormatOptions::default(),
            &mut context,
        )
        .map(|_| ())
        .map_err(|error| error.message)
}

fn relationships(entries: &[(&str, &str, &str)]) -> String {
    let entries: String = entries
        .iter()
        .map(|(id, kind, target)| {
            format!(r#"<Relationship Id="{id}" Type="{OFFICE}/{kind}" Target="{target}"/>"#)
        })
        .collect();
    format!(r#"<Relationships xmlns="{RELATIONSHIPS}">{entries}</Relationships>"#)
}

fn docx(body: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "_rels/.rels",
            relationships(&[("r", "officeDocument", "word/document.xml")]),
        ),
        (
            "word/document.xml",
            format!(
                r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
            ),
        ),
    ]
}

fn odt(body: &str) -> Vec<(&'static str, String)> {
    let root = |name: &str, content: &str| {
        format!(
            r#"<office:{name} xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0">{content}</office:{name}>"#
        )
    };
    vec![
        (
            "content.xml",
            root(
                "document-content",
                &format!("<office:body><office:text>{body}</office:text></office:body>"),
            ),
        ),
        ("styles.xml", root("document-styles", "<office:styles/>")),
    ]
}

fn epub(body: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "META-INF/container.xml",
            r#"<container><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>"#
                .into(),
        ),
        (
            "book.opf",
            r#"<package><metadata/><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>"#.into(),
        ),
        ("c.xhtml", format!("<html><body>{body}</body></html>")),
    ]
}

fn pptx(body: &str) -> Vec<(&'static str, String)> {
    const NAMESPACES: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
    vec![
        (
            "_rels/.rels",
            relationships(&[("r", "officeDocument", "ppt/presentation.xml")]),
        ),
        (
            "ppt/presentation.xml",
            format!(
                r#"<p:presentation {NAMESPACES}><p:sldIdLst><p:sldId id="256" r:id="s"/></p:sldIdLst></p:presentation>"#
            ),
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            relationships(&[("s", "slide", "slides/slide1.xml")]),
        ),
        (
            "ppt/slides/slide1.xml",
            format!(
                r#"<p:sld {NAMESPACES}><p:cSld><p:spTree><p:sp><p:txBody>{body}</p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#
            ),
        ),
    ]
}

#[test]
fn words_and_markup_of_every_package_format_count_against_the_node_limit() {
    let words = |count: usize| "a ".repeat(count);
    type Package = fn(&str) -> Vec<(&'static str, String)>;
    let formats: [(&str, Package, [&str; 2], &str); 4] = [
        (
            "docx",
            docx,
            ["<w:p><w:r><w:t>", "</w:t></w:r></w:p>"],
            "<w:p/>",
        ),
        ("odt", odt, ["<text:p>", "</text:p>"], "<text:p/>"),
        ("epub", epub, ["<p>", "</p>"], "<hr/>"),
        (
            "pptx",
            pptx,
            ["<a:p><a:r><a:t>", "</a:t></a:r></a:p>"],
            "<a:p/>",
        ),
    ];
    for (format, package, [open, close], empty) in formats {
        let text = |count| package(&format!("{open}{}{close}", words(count)));
        read(format, &text(100), 400).unwrap_or_else(|error| panic!("{format}: {error}"));
        for bomb in [text(5000), package(&empty.repeat(5000))] {
            let error = read(format, &bomb, 400).unwrap_err();
            assert!(error.contains("nodes"), "{format}: {error}");
        }
    }
}

#[test]
fn tables_and_headings_count_as_more_than_their_tags() {
    type Package = fn(&str) -> Vec<(&'static str, String)>;
    let markup: [(&str, Package, &str, &str); 4] = [
        (
            "docx",
            docx,
            "<w:tbl><w:tr><w:tc/></w:tr></w:tbl>",
            "<w:p/>",
        ),
        (
            "odt",
            odt,
            "<table:table><table:table-row><table:table-cell/></table:table-row></table:table>",
            "<text:p/>",
        ),
        (
            "odt",
            odt,
            r#"<text:h text:outline-level="1"/>"#,
            "<text:p/>",
        ),
        ("epub", epub, "<H1>", "<hr>"),
    ];
    for (format, package, expensive, plain) in markup {
        let count = 60;
        read(format, &package(&plain.repeat(2 * count)), 400).unwrap();
        let error = read(format, &package(&expensive.repeat(count)), 400).unwrap_err();
        assert!(error.contains("nodes"), "{format} {expensive}: {error}");
    }
}

#[test]
fn a_note_that_many_references_repeat_counts_every_time() {
    let mut parts = docx(&format!(
        "<w:p>{}</w:p>",
        r#"<w:r><w:footnoteReference w:id="2"/></w:r>"#.repeat(40)
    ));
    let note = |words: usize| {
        format!(
            r#"<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnote w:id="2"><w:p><w:r><w:t>{}</w:t></w:r></w:p></w:footnote></w:footnotes>"#,
            "a ".repeat(words)
        )
    };
    parts.push(("word/footnotes.xml", note(1)));
    read("docx", &parts, 1000).unwrap();
    parts.pop();
    parts.push(("word/footnotes.xml", note(100)));
    let error = read("docx", &parts, 1000).unwrap_err();
    assert!(error.contains("node limit"), "{error}");
}
