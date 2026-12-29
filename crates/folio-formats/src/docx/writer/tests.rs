use super::DocxWriter;
use crate::{
    office_package::OfficePackage,
    package::PackageLimits,
    registry::{BufferedOutput, FormatOptions, Writer},
};
use folio_core::{
    model::{
        Attr, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
        MathType, MetaValue, Target,
    },
    resource::{ConversionContext, ResourceOptions},
};
use std::io::Cursor;

struct Output(OfficePackage<Cursor<Vec<u8>>>);

impl Output {
    fn part(&mut self, name: &str) -> String {
        String::from_utf8(self.0.read_part(name).unwrap()).unwrap()
    }
}

fn write_with(document: &Document, options: &FormatOptions) -> Output {
    let mut context = ConversionContext::new(ResourceOptions {
        input_base: std::env::temp_dir(),
        allowed_roots: Vec::new(),
        search_paths: Vec::new(),
        quotas: Default::default(),
        source: None,
    })
    .unwrap();
    let mut output = BufferedOutput::default();
    DocxWriter
        .write(document, options, &mut context, &mut output)
        .unwrap();
    // Opening checks content types and that every relationship has its part.
    Output(OfficePackage::open(Cursor::new(output.main), PackageLimits::default()).unwrap())
}

fn write(blocks: Vec<Block>) -> Output {
    let document = Document {
        blocks,
        ..Document::empty()
    };
    write_with(&document, &FormatOptions::default())
}

fn word(text: &str) -> Inline {
    Inline::Str(text.to_owned())
}

fn para(text: &str) -> Block {
    Block::Para(vec![word(text)])
}

#[test]
fn nested_formatting_becomes_one_set_of_run_properties() {
    let mut output = write(vec![Block::Para(vec![Inline::Emph(vec![Inline::Strong(
        vec![word("a<b")],
    )])])]);
    assert_eq!(output.0.office_document().unwrap(), "word/document.xml");
    assert!(output.part("word/document.xml").contains(
        "<w:r><w:rPr><w:b /><w:bCs /><w:i /><w:iCs /></w:rPr><w:t xml:space=\"preserve\">a&lt;b</w:t></w:r>"
    ));
}

#[test]
fn carriage_returns_at_the_end_of_code_lines_are_kept() {
    for class in [None, Some("numberLines")] {
        let attr = Attr {
            classes: class.map(str::to_owned).into_iter().collect(),
            ..Attr::default()
        };
        let mut output = write(vec![Block::CodeBlock(attr, "a\r\n\r\nb\r\n".to_owned())]);
        let document = output.part("word/document.xml");
        for line in ["a\r", "\r", "b\r"] {
            assert!(
                document.contains(&format!("<w:t xml:space=\"preserve\">{line}</w:t>")),
                "{class:?} {line:?}: {document}"
            );
        }
    }
}

#[test]
fn links_and_headings_agree_on_bookmark_names() {
    let link = |url: &str| {
        Block::Para(vec![Inline::Link(
            Attr::empty(),
            vec![word("go")],
            Target {
                url: url.to_owned(),
                title: String::new(),
            },
        )])
    };
    let heading = |identifier: &str| {
        Block::Header(
            1,
            Attr {
                identifier: identifier.to_owned(),
                ..Attr::empty()
            },
            vec![word("H")],
        )
    };
    let mut output = write(vec![
        heading("plain"),
        heading("survey-day"),
        link("#survey-day"),
        link("https://example.org/?a&b"),
    ]);
    let document = output.part("word/document.xml");
    // A name Word would refuse is replaced by a digest of it.
    let hashed = "_1cf10746108bb9c1562fe22e5de8811245fca78";
    assert!(document.contains("w:name=\"_plain\""));
    assert!(document.contains(&format!("w:name=\"{hashed}\"")));
    assert!(document.contains(&format!("<w:hyperlink w:anchor=\"{hashed}\">")));
    let relationships = output.part("word/_rels/document.xml.rels");
    assert!(
        relationships.contains("Target=\"https://example.org/?a&amp;b\" TargetMode=\"External\"")
    );
}

#[test]
fn list_items_carry_their_number_once_and_restart_where_asked() {
    let mut output = write(vec![Block::OrderedList(
        ListAttributes {
            start: 5,
            style: ListNumberStyle::LowerRoman,
            delimiter: ListNumberDelimiter::OneParen,
        },
        vec![
            vec![para("one"), para("more")],
            vec![Block::BulletList(vec![vec![Block::Plain(vec![word("x")])]])],
        ],
    )]);
    let document = output.part("word/document.xml");
    let marker = |level: u32, number: u32| {
        format!("<w:numPr><w:ilvl w:val=\"{level}\" /><w:numId w:val=\"{number}\" /></w:numPr>")
    };
    assert_eq!(document.matches(&marker(0, 1001)).count(), 2);
    assert_eq!(document.matches(&marker(1, 1002)).count(), 1);
    assert!(document.contains("<w:ind w:left=\"720\" w:firstLine=\"0\" />"));
    let numbering = output.part("word/numbering.xml");
    assert!(numbering.contains("<w:num w:numId=\"1001\"><w:abstractNumId w:val=\"99525\" />"));
    assert!(numbering.contains("<w:numFmt w:val=\"lowerRoman\" /><w:lvlText w:val=\"%1)\" />"));
}

#[test]
fn nested_notes_are_all_written() {
    let note = |blocks| Block::Para(vec![word("t"), Inline::Note(blocks)]);
    let mut output = write(vec![note(vec![note(vec![para("inner")])])]);
    let notes = output.part("word/footnotes.xml");
    assert_eq!(notes.matches("<w:footnoteRef />").count(), 2);
    assert_eq!(notes.matches("<w:footnoteReference ").count(), 1);
}

#[test]
fn displayed_formulas_leave_their_paragraph() {
    let mut output = write(vec![Block::Para(vec![
        word("a"),
        Inline::Math(MathType::DisplayMath, "x^2".into()),
        word("b"),
    ])]);
    let document = output.part("word/document.xml");
    assert_eq!(document.matches("<w:p>").count(), 3);
    assert!(document.contains("<m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e>"));
}

#[test]
fn metadata_fills_the_title_block_and_the_properties() {
    let mut document = Document::empty();
    document
        .metadata
        .insert("title".into(), MetaValue::Inlines(vec![word("T & U")]));
    document
        .metadata
        .insert("status".into(), MetaValue::String("draft".into()));
    let mut output = write_with(&document, &FormatOptions::default());
    assert!(
        output
            .part("word/document.xml")
            .contains("<w:pStyle w:val=\"Title\" />")
    );
    assert!(
        output
            .part("docProps/core.xml")
            .contains("<dc:title>T &amp; U</dc:title>")
    );
    assert!(
        output
            .part("docProps/custom.xml")
            .contains("name=\"status\"><vt:lpwstr>draft</vt:lpwstr>")
    );
}

#[test]
fn section_numbers_and_contents_follow_the_options() {
    let document = Document {
        blocks: vec![
            Block::Header(1, Attr::empty(), vec![word("A")]),
            Block::Header(2, Attr::empty(), vec![word("B")]),
        ],
        ..Document::empty()
    };
    let options = FormatOptions {
        number_sections: true,
        table_of_contents: true,
        ..FormatOptions::default()
    };
    let text = write_with(&document, &options).part("word/document.xml");
    assert!(text.contains("<w:t xml:space=\"preserve\">1.1</w:t></w:r><w:r><w:tab /></w:r>"));
    assert!(text.contains("TOC \\o &quot;1-3&quot; \\h \\z \\u"));
}

#[test]
fn a_reference_document_supplies_the_unwritten_parts() {
    let reference = include_bytes!("../../../../../tests/compat/docx/writer/reference.docx");
    let options = FormatOptions {
        reference_doc: Some(reference.to_vec()),
        ..FormatOptions::default()
    };
    let mut output = write_with(&Document::empty(), &options);
    let mut source = OfficePackage::open(Cursor::new(reference), PackageLimits::default()).unwrap();
    for part in ["docProps/app.xml", "word/theme/theme1.xml"] {
        assert_eq!(
            output.part(part).into_bytes(),
            source.read_part(part).unwrap()
        );
    }
    // The checked-in file is built from the parts that ship as the default.
    let mut default = write(vec![]);
    assert_eq!(
        output.part("word/styles.xml"),
        default.part("word/styles.xml")
    );
}

#[test]
fn the_document_language_replaces_the_one_of_its_scripts() {
    use super::package::replace_language;
    let styles = |attributes: &str| {
        format!("<w:styles><w:docDefaults><w:lang {attributes}/></w:docDefaults></w:styles>")
    };
    let own = styles(r#"w:val="de-DE" w:eastAsia="ja-JP" w:bidi="ar-SA""#);
    for (language, expected) in [
        (
            "de_at",
            r#"w:val="de-AT" w:eastAsia="ja-JP" w:bidi="ar-SA""#,
        ),
        (
            "zh-hant-tw",
            r#"w:val="de-DE" w:eastAsia="zh-Hant-TW" w:bidi="ar-SA""#,
        ),
        ("he", r#"w:val="de-DE" w:eastAsia="ja-JP" w:bidi="he""#),
        (
            "en-GB-oed",
            r#"w:val="en-GB" w:eastAsia="ja-JP" w:bidi="ar-SA""#,
        ),
        ("x", r#"w:val="de-DE" w:eastAsia="ja-JP" w:bidi="ar-SA""#),
    ] {
        assert_eq!(
            replace_language(&own, language),
            styles(expected),
            "{language}"
        );
    }
    // Pandoc adds none where the reference document has none.
    let western = styles(r#"w:val="en-US""#);
    assert_eq!(replace_language(&western, "ja"), western);
}
