use super::*;
use crate::package::write_deterministic;
use folio_core::resource::{ResourceOptions, ResourceQuotas};
use std::collections::BTreeMap;

const NAMESPACES: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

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

fn relationships(entries: &[(&str, &str, &str)]) -> Vec<u8> {
    let entries: String = entries
        .iter()
        .map(|(id, kind, target)| {
            format!(r#"<Relationship Id="{id}" Type="urn:x/{kind}" Target="{target}"/>"#)
        })
        .collect();
    format!("<Relationships>{entries}</Relationships>").into_bytes()
}

/// A presentation that lists its two slides against their file order.
fn package(shapes: &str) -> Vec<u8> {
    let slide = |shapes: &str| {
        format!("<p:sld {NAMESPACES}><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:sld>")
            .into_bytes()
    };
    let presentation = format!(
        r#"<p:presentation {NAMESPACES}><p:sldIdLst><p:sldId r:id="b"/><p:sldId r:id="a"/></p:sldIdLst></p:presentation>"#
    );
    let chart = format!(
        r#"<c:chartSpace {NAMESPACES}><c:chart><c:plotArea><c:barChart><c:ser><c:val><c:numLit><c:pt idx="4000000000"><c:v>1</c:v></c:pt></c:numLit></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#
    );
    write_deterministic(&BTreeMap::from([
        (
            "_rels/.rels".into(),
            relationships(&[("r", "officeDocument", "ppt/presentation.xml")]),
        ),
        ("ppt/presentation.xml".into(), presentation.into_bytes()),
        (
            "ppt/_rels/presentation.xml.rels".into(),
            relationships(&[
                ("a", "slide", "slides/1.xml"),
                ("b", "slide", "slides/2.xml"),
            ]),
        ),
        ("ppt/slides/1.xml".into(), slide("")),
        ("ppt/slides/2.xml".into(), slide(shapes)),
        (
            "ppt/slides/_rels/2.xml.rels".into(),
            relationships(&[("c", "chart", "../chart.xml")]),
        ),
        ("ppt/chart.xml".into(), chart.into_bytes()),
    ]))
    .unwrap()
}

fn read_shapes(shapes: &str) -> Result<Document, String> {
    read(&package(shapes), &mut context())
}

fn paragraph(level: usize, text: &str) -> String {
    format!(
        r#"<a:p><a:pPr lvl="{level}"><a:buChar char="-"/></a:pPr><a:r><a:t>{text}</a:t></a:r></a:p>"#
    )
}

fn list_depth(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|block| match block {
            Block::BulletList(items) => {
                1 + items.iter().map(|item| list_depth(item)).max().unwrap_or(0)
            }
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

#[test]
fn slides_follow_the_presentation_and_not_their_file_names() {
    let title = r#"<p:sp><p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>First</a:t></a:r></a:p></p:txBody></p:sp>"#;
    let document = read_shapes(title).unwrap();
    let headings: Vec<_> = document
        .blocks
        .iter()
        .map(|block| match block {
            Block::Header(2, attr, content) => (attr.identifier.as_str(), content.len()),
            other => panic!("unexpected block {other:?}"),
        })
        .collect();
    assert_eq!(headings, [("slide-1", 1), ("slide-2", 3)]);
}

#[test]
fn list_levels_beyond_the_limit_do_not_nest_further() {
    let body: String = (0..5_000).map(|level| paragraph(level, "x")).collect();
    let document = read_shapes(&format!("<p:sp><p:txBody>{body}</p:txBody></p:sp>")).unwrap();
    let depth = list_depth(&document.blocks);
    assert!((9..100).contains(&depth), "{depth}");
}

#[test]
fn a_chart_cannot_ask_for_more_points_than_the_limit() {
    let frame = r#"<p:graphicFrame><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart r:id="c"/></a:graphicData></a:graphic></p:graphicFrame>"#;
    assert!(read_shapes(frame).is_err());
}

#[test]
fn damaged_packages_are_rejected() {
    let package = package("");
    assert!(read(&package[..package.len() / 2], &mut context()).is_err());
    assert!(read(b"not a package", &mut context()).is_err());
    assert!(read_shapes("<p:sp>").is_err());
}
