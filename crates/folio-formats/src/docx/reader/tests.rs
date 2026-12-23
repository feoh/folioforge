use super::DocxReader;
use crate::registry::{FormatOptions, Reader, TrackChanges};
use folio_core::{
    model::{Alignment, Attr, Block, Document, Inline, MathType, MetaValue},
    resource::{ConversionContext, ResourceOptions},
};

const WORD_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const ROOT_RELATIONSHIPS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

fn test_context() -> ConversionContext {
    ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: Some("docx-test.docx".into()),
    })
    .unwrap()
}

fn test_package(document_xml: &str, root_relationships: &str) -> Vec<u8> {
    let members = std::collections::BTreeMap::from([
        ("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_vec()),
        ("_rels/.rels".into(), root_relationships.as_bytes().to_vec()),
        ("word/document.xml".into(), document_xml.as_bytes().to_vec()),
    ]);
    crate::package::write_deterministic(&members).unwrap()
}

#[test]
fn maps_empty_paragraph_tabs_and_line_breaks() {
    let bytes = include_bytes!("../../../../../tests/compat/docx/reader/ordinary-probe.docx");
    let document = DocxReader
        .read(bytes, &FormatOptions::default(), &mut test_context())
        .unwrap();
    assert_eq!(document.blocks.len(), 2);
    assert!(
        matches!(document.blocks[1], Block::Para(ref inlines) if inlines.contains(&Inline::LineBreak))
    );
}

#[test]
fn rejects_missing_body() {
    let bytes = test_package(
        &format!(r#"<w:document xmlns:w="{}"/>"#, WORD_NS),
        ROOT_RELATIONSHIPS,
    );
    let error = DocxReader
        .read(&bytes, &FormatOptions::default(), &mut test_context())
        .unwrap_err();
    assert!(error.message.contains("no document body"));
}

#[test]
fn accepts_empty_body_and_paragraph_in_valid_contexts() {
    for (xml, expected_blocks) in [
        (
            format!(
                r#"<w:document xmlns:w="{}"><w:body/></w:document>"#,
                WORD_NS
            ),
            0,
        ),
        (
            format!(
                r#"<w:document xmlns:w="{}"><w:body><w:p/></w:body></w:document>"#,
                WORD_NS
            ),
            0,
        ),
    ] {
        let bytes = test_package(&xml, ROOT_RELATIONSHIPS);
        let document = DocxReader
            .read(&bytes, &FormatOptions::default(), &mut test_context())
            .unwrap();
        assert_eq!(document.blocks.len(), expected_blocks);
    }
}

#[test]
fn preserves_cdata_inside_word_text() {
    let xml = format!(
        r#"<w:document xmlns:w="{}"><w:body><w:p><w:r><w:t>before<![CDATA[inside & literal]]>after</w:t></w:r></w:p></w:body></w:document>"#,
        WORD_NS
    );
    let bytes = test_package(&xml, ROOT_RELATIONSHIPS);
    let document = DocxReader
        .read(&bytes, &FormatOptions::default(), &mut test_context())
        .unwrap();
    assert!(matches!(
        &document.blocks[0],
        Block::Para(inlines)
            if inlines == &[
                Inline::Str("beforeinside".into()),
                Inline::Space,
                Inline::Str("&".into()),
                Inline::Space,
                Inline::Str("literalafter".into()),
            ]
    ));
}

#[test]
fn decodes_predefined_and_numeric_xml_references_in_text() {
    let xml = format!(
        r#"<w:document xmlns:w="{}"><w:body><w:p><w:r><w:t>A&amp;B&#x21;&#67;</w:t></w:r></w:p></w:body></w:document>"#,
        WORD_NS
    );
    let bytes = test_package(&xml, ROOT_RELATIONSHIPS);
    let document = DocxReader
        .read(&bytes, &FormatOptions::default(), &mut test_context())
        .unwrap();
    assert!(
        matches!(&document.blocks[0], Block::Para(inlines) if inlines == &[Inline::Str("A&B!C".into())])
    );
}

#[test]
fn rejects_mismatched_and_truncated_main_document_nesting() {
    let malformed = [
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>x</w:r></w:t></w:p></w:body></w:document>"#,
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>x</w:t></w:r>"#,
    ];
    for xml in malformed {
        let bytes = test_package(xml, ROOT_RELATIONSHIPS);
        assert!(
            DocxReader
                .read(&bytes, &FormatOptions::default(), &mut test_context())
                .is_err()
        );
    }
}

#[test]
fn enforces_main_document_depth_quota_at_boundary() {
    let xml = format!(
        r#"<w:document xmlns:w="{}"><w:body><w:p><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"#,
        WORD_NS
    );
    let bytes = test_package(&xml, ROOT_RELATIONSHIPS);
    let quotas = folio_core::resource::ResourceQuotas {
        max_depth: 5,
        ..Default::default()
    };
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas,
        source: Some("depth.docx".into()),
    })
    .unwrap();
    assert!(
        DocxReader
            .read(&bytes, &FormatOptions::default(), &mut context)
            .is_ok()
    );
    context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: folio_core::resource::ResourceQuotas {
            max_depth: 4,
            ..Default::default()
        },
        source: Some("depth.docx".into()),
    })
    .unwrap();
    let error = DocxReader
        .read(&bytes, &FormatOptions::default(), &mut context)
        .unwrap_err();
    assert!(error.message.contains("depth limit"));
}

#[test]
fn reads_revision_text_using_the_selected_policy() {
    let bytes = include_bytes!("../../../../../tests/compat/docx/reader/revision-policy.docx");
    for (policy, expected) in [
        (TrackChanges::Accept, "before inserted after"),
        (TrackChanges::Reject, "before deleted after"),
    ] {
        let document = DocxReader
            .read(
                bytes,
                &FormatOptions {
                    track_changes: Some(policy),
                    ..FormatOptions::default()
                },
                &mut test_context(),
            )
            .unwrap();
        let Block::Para(inlines) = &document.blocks[0] else {
            panic!("expected paragraph")
        };
        let text = inlines
            .iter()
            .map(|inline| match inline {
                Inline::Str(text) => text.as_str(),
                Inline::Space => " ",
                _ => panic!("unexpected inline: {inline:?}"),
            })
            .collect::<String>();
        assert_eq!(text, expected);
    }
    let document = DocxReader
        .read(
            bytes,
            &FormatOptions {
                track_changes: Some(TrackChanges::All),
                ..FormatOptions::default()
            },
            &mut test_context(),
        )
        .unwrap();
    let Block::Para(inlines) = &document.blocks[0] else {
        panic!("expected paragraph")
    };
    assert!(
        inlines
            .iter()
            .any(|inline| matches!(inline, Inline::Span(attr, _) if attr.classes == ["insertion"]))
    );
    assert!(
        inlines
            .iter()
            .any(|inline| matches!(inline, Inline::Span(attr, _) if attr.classes == ["deletion"]))
    );
}

#[test]
fn defaults_tracked_changes_to_accept() {
    let bytes = include_bytes!("../../../../../tests/compat/docx/reader/revision-policy.docx");
    let document = DocxReader
        .read(bytes, &FormatOptions::default(), &mut test_context())
        .unwrap();
    let Block::Para(inlines) = &document.blocks[0] else {
        panic!("expected paragraph")
    };
    let text = inlines
        .iter()
        .map(|inline| match inline {
            Inline::Str(text) => text.as_str(),
            Inline::Space => " ",
            _ => panic!("unexpected inline: {inline:?}"),
        })
        .collect::<String>();
    assert_eq!(text, "before inserted after");
}

fn part(content: &str, root: &str) -> Vec<u8> {
    format!(
        r#"<w:{root} xmlns:w="{WORD_NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{content}</w:{root}>"#
    )
    .into_bytes()
}

/// Read a body together with the side parts that the tests share.
fn read_body(body: &str) -> Document {
    let style = |kind: &str, id: &str, name: &str, rest: &str| {
        format!(
            r#"<w:style w:type="{kind}" w:styleId="{id}"><w:name w:val="{name}"/>{rest}</w:style>"#
        )
    };
    let styles = [
        style("paragraph", "T", "Title", ""),
        style("paragraph", "A", "Author", ""),
        style("paragraph", "H1", "heading 1", ""),
        style("paragraph", "Mine", "My Head", r#"<w:basedOn w:val="H1"/>"#),
        style("paragraph", "Q", "Block Text", ""),
        style("paragraph", "C", "Source Code", ""),
        style("paragraph", "Cap", "Table Caption", ""),
        style("paragraph", "Term", "Definition Term", ""),
        style("paragraph", "Def", "Definition", ""),
        style("character", "V", "Verbatim Char", ""),
        style(
            "character",
            "Loop",
            "Loop",
            r#"<w:basedOn w:val="Loop"/><w:rPr><w:i/></w:rPr>"#,
        ),
    ]
    .concat();
    let level = |level: u32, format: &str, text: &str| {
        format!(
            r#"<w:lvl w:ilvl="{level}"><w:start w:val="1"/><w:numFmt w:val="{format}"/><w:lvlText w:val="{text}"/><w:pPr><w:ind w:left="{}"/></w:pPr></w:lvl>"#,
            720 * (level + 1)
        )
    };
    let numbering = format!(
        r#"<w:abstractNum w:abstractNumId="1">{}{}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="7"/></w:lvlOverride></w:num>"#,
        level(0, "decimal", "%1."),
        level(1, "bullet", "o"),
    );
    let members = std::collections::BTreeMap::from([
        ("[Content_Types].xml".to_owned(), b"<Types/>".to_vec()),
        ("_rels/.rels".into(), ROOT_RELATIONSHIPS.into()),
        (
            "word/document.xml".into(),
            part(&format!("<w:body>{body}</w:body>"), "document"),
        ),
        ("word/styles.xml".into(), part(&styles, "styles")),
        ("word/numbering.xml".into(), part(&numbering, "numbering")),
        (
            "word/footnotes.xml".into(),
            part(
                r#"<w:footnote w:id="2"><w:p><w:r><w:t>note</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r></w:p></w:footnote>"#,
                "footnotes",
            ),
        ),
    ]);
    let bytes = crate::package::write_deterministic(&members).unwrap();
    DocxReader
        .read(&bytes, &FormatOptions::default(), &mut test_context())
        .unwrap()
}

fn run(text: &str, properties: &str) -> String {
    format!(r#"<w:r><w:rPr>{properties}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn paragraph(style: &str, properties: &str, content: &str) -> String {
    let style = if style.is_empty() {
        String::new()
    } else {
        format!(r#"<w:pStyle w:val="{style}"/>"#)
    };
    format!("<w:p><w:pPr>{style}{properties}</w:pPr>{content}</w:p>")
}

fn word(text: &str) -> Inline {
    Inline::Str(text.to_owned())
}

#[test]
fn leading_title_and_authors_become_metadata() {
    let document = read_body(&format!(
        "{}{}{}{}",
        paragraph("T", "", &run("Top", "")),
        paragraph("A", "", &run("Ann", "")),
        paragraph("A", "", &run("Bo", "")),
        paragraph("", "", &run("text", "")),
    ));
    assert_eq!(
        document.metadata["title"],
        MetaValue::Inlines(vec![word("Top")])
    );
    assert_eq!(
        document.metadata["author"],
        MetaValue::List(vec![
            MetaValue::Inlines(vec![word("Ann")]),
            MetaValue::Inlines(vec![word("Bo")]),
        ])
    );
    assert_eq!(document.blocks, [Block::Para(vec![word("text")])]);
}

#[test]
fn neighboring_runs_share_formatting() {
    let document = read_body(&paragraph(
        "",
        "",
        &[
            run("a ", "<w:b/>"),
            run("b ", "<w:b/><w:i/>"),
            run("c", ""),
            run("d", r#"<w:rStyle w:val="V"/>"#),
            run("e", r#"<w:rStyle w:val="Loop"/>"#),
        ]
        .concat(),
    ));
    assert_eq!(
        document.blocks,
        [Block::Para(vec![
            Inline::Strong(vec![
                word("a"),
                Inline::Space,
                Inline::Emph(vec![word("b"), Inline::Space]),
            ]),
            word("c"),
            Inline::Code(Attr::empty(), "d".into()),
            Inline::Emph(vec![word("e")]),
        ])]
    );
}

#[test]
fn heading_bookmarks_lead_to_the_generated_identifier() {
    let document = read_body(&format!(
        "{}{}",
        paragraph(
            "Mine",
            "",
            &format!(
                r#"<w:bookmarkStart w:id="1" w:name="_Toc1"/>{}"#,
                run("Field notes", "")
            )
        ),
        paragraph(
            "",
            "",
            &format!(
                r#"<w:hyperlink w:anchor="_Toc1">{}</w:hyperlink>"#,
                run("up", "")
            )
        ),
    ));
    let Block::Header(1, attr, _) = &document.blocks[0] else {
        panic!("expected a heading: {:?}", document.blocks[0]);
    };
    assert_eq!(attr.identifier, "field-notes");
    assert_eq!(attr.classes, ["My-Head"]);
    let Block::Para(inlines) = &document.blocks[1] else {
        panic!("expected a paragraph");
    };
    assert!(matches!(&inlines[0], Inline::Link(_, _, target) if target.url == "#field-notes"));
}

#[test]
fn numbered_paragraphs_nest_and_take_in_their_continuations() {
    let item = |number: u32, level: u32, text: &str| {
        paragraph(
            "",
            &format!(r#"<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{number}"/></w:numPr>"#),
            &run(text, ""),
        )
    };
    let document = read_body(&format!(
        "{}{}{}{}{}",
        item(1, 0, "one"),
        paragraph("", r#"<w:ind w:left="720"/>"#, &run("more", "")),
        item(1, 1, "deep"),
        paragraph("", "", &run("break", "")),
        item(2, 0, "seven"),
    ));
    let para = |text: &str| Block::Para(vec![word(text)]);
    let [
        Block::OrderedList(first, items),
        _,
        Block::OrderedList(second, _),
    ] = document.blocks.as_slice()
    else {
        panic!("unexpected blocks: {:?}", document.blocks);
    };
    assert_eq!((first.start, second.start), (1, 7));
    assert_eq!(
        items[..],
        [vec![
            para("one"),
            para("more"),
            Block::BulletList(vec![vec![para("deep")]])
        ]]
    );
}

#[test]
fn tables_take_merges_alignment_and_the_caption_next_to_them() {
    let cell = |properties: &str, justify: &str, text: &str| {
        format!(
            "<w:tc><w:tcPr>{properties}</w:tcPr>{}</w:tc>",
            paragraph("", &format!(r#"<w:jc w:val="{justify}"/>"#), &run(text, ""))
        )
    };
    let document = read_body(&format!(
        r#"{}<w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>"#,
        paragraph("Cap", "", &run("Counts", "")),
        cell(r#"<w:vMerge w:val="restart"/>"#, "right", "a"),
        cell("", "center", "b"),
        cell("<w:vMerge/>", "", ""),
        cell("", "", "c"),
    ));
    let [Block::Table(table)] = document.blocks.as_slice() else {
        panic!("expected one table: {:?}", document.blocks);
    };
    assert_eq!(table.caption.long, [Block::Para(vec![word("Counts")])]);
    assert_eq!(table.columns[0].alignment, Alignment::Right);
    assert_eq!(table.columns[0].width, Some(2000.0 / 9350.0));
    let rows = &table.bodies[0].body_rows;
    assert_eq!((rows[0].cells.len(), rows[0].cells[0].row_span), (2, 2));
    assert_eq!(rows[1].cells.len(), 1);
}

#[test]
fn terms_quotes_and_code_group_with_their_neighbors() {
    let document = read_body(&format!(
        "{}{}{}{}{}{}",
        paragraph("Term", "", &run("term", "")),
        paragraph("Def", "", &run("meaning", "")),
        paragraph("Q", "", &run("q1", "")),
        paragraph("Q", "", &run("q2", "")),
        paragraph("C", "", &run("x  = 1", "")),
        paragraph("C", "", "<w:r><w:tab/><w:t>y</w:t></w:r>"),
    ));
    let para = |text: &str| Block::Para(vec![word(text)]);
    assert_eq!(
        document.blocks,
        [
            Block::DefinitionList(vec![(vec![word("term")], vec![vec![para("meaning")]])]),
            Block::BlockQuote(vec![para("q1"), para("q2")]),
            Block::CodeBlock(Attr::empty(), "x  = 1\n\ty".into()),
        ]
    );
}

#[test]
fn a_note_that_refers_to_itself_is_read_once() {
    let document = read_body(&paragraph(
        "",
        "",
        r#"<w:r><w:footnoteReference w:id="2"/></w:r>"#,
    ));
    assert_eq!(
        document.blocks,
        [Block::Para(vec![Inline::Note(vec![Block::Para(vec![
            word("note"),
            Inline::Note(vec![]),
        ])])])]
    );
}

#[test]
fn formulas_become_tex() {
    let text = |text: &str| format!("<m:r><m:t>{text}</m:t></m:r>");
    let formula = format!(
        "<m:oMath>{}<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f><m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup></m:oMath>",
        text("d="),
        text("n+1"),
        text("α"),
        text("xy"),
        text("2"),
    );
    let document = read_body(&paragraph("", "", &formula));
    assert_eq!(
        document.blocks,
        [Block::Para(vec![Inline::Math(
            MathType::InlineMath,
            "d = \\frac{n + 1}{\\alpha}{xy}^{2}".into()
        )])]
    );
}

/// A document whose paragraph opens comment 1, with these comments.
fn read_comments(comments: &str) -> Result<Document, String> {
    let root = format!(r#"xmlns:w="{WORD_NS}""#);
    let body = r#"<w:p><w:commentRangeStart w:id="1"/><w:r><w:t>x</w:t></w:r></w:p>"#;
    let members = std::collections::BTreeMap::from([
        ("_rels/.rels".into(), ROOT_RELATIONSHIPS.as_bytes().to_vec()),
        (
            "word/document.xml".into(),
            format!("<w:document {root}><w:body>{body}</w:body></w:document>").into_bytes(),
        ),
        (
            "word/comments.xml".into(),
            format!("<w:comments {root}>{comments}</w:comments>").into_bytes(),
        ),
    ]);
    let options = FormatOptions {
        track_changes: Some(TrackChanges::All),
        ..FormatOptions::default()
    };
    DocxReader
        .read(
            &crate::package::write_deterministic(&members).unwrap(),
            &options,
            &mut test_context(),
        )
        .map_err(|error| error.message)
}

fn comment(id: usize, opened: &[usize]) -> String {
    let opened = opened
        .iter()
        .map(|id| format!(r#"<w:commentRangeStart w:id="{id}"/>"#))
        .collect::<String>();
    format!(
        r#"<w:comment w:id="{id}" w:author="A"><w:p>{opened}<w:r><w:t>c{id}</w:t></w:r></w:p></w:comment>"#
    )
}

#[test]
fn comments_that_contain_each_other_are_read_once() {
    let document = read_comments(&(comment(1, &[2]) + &comment(2, &[1, 2]))).unwrap();
    let Block::Para(content) = &document.blocks[0] else {
        panic!("{:?}", document.blocks);
    };
    let Inline::Span(_, outer) = &content[0] else {
        panic!("{content:?}");
    };
    assert!(matches!(&outer[0], Inline::Span(_, inner) if *inner == [word("c2")]));
    assert_eq!(outer[1..], [word("c1")]);
}

#[test]
fn comments_that_multiply_stop_at_the_node_limit() {
    let chain = (1..30)
        .map(|id| comment(id, &[id + 1; 10]))
        .collect::<String>();
    let error = read_comments(&chain).unwrap_err();
    assert!(error.contains("node limit"), "{error}");
}
