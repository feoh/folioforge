use folio_core::{
    model::{Block, Inline},
    resource::ConversionContext,
};
use folio_formats::opendocument::{OpenDocumentReader, emit_content};
use folio_formats::registry::{FormatOptions, Reader};

const CONTENT: &str = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"><office:automatic-styles><style:style style:name="BoldStyle"><style:text-properties fo:font-weight="bold"/></style:style><style:style style:name="ItalicStyle"><style:text-properties fo:font-style="italic"/></style:style></office:automatic-styles><office:body><office:text><text:p><text:span text:style-name="BoldStyle">bold</text:span><text:span text:style-name="ItalicStyle">italic</text:span><text:span text:style-name="Missing">plain</text:span></text:p></office:text></office:body></office:document-content>"#;

fn read(xml: &[u8]) -> folio_core::model::Document {
    OpenDocumentReader
        .read(
            xml,
            &FormatOptions::default(),
            &mut ConversionContext::new(folio_core::resource::ResourceOptions {
                input_base: std::env::current_dir().unwrap(),
                allowed_roots: Vec::new(),
                search_paths: Vec::new(),
                quotas: folio_core::resource::ResourceQuotas::default(),
                source: None,
            })
            .unwrap(),
        )
        .unwrap()
}

#[test]
fn styles_are_resolved_and_missing_styles_fall_back_to_span() {
    let doc = read(CONTENT.as_bytes());
    let Block::Para(inlines) = &doc.blocks[0] else {
        panic!("expected paragraph")
    };
    assert!(
        matches!(&inlines[0], Inline::Strong(children) if children == &[Inline::Str("bold".into())]),
        "actual: {:?}",
        inlines
    );
    assert!(
        matches!(&inlines[1], Inline::Emph(children) if children == &[Inline::Str("italic".into())])
    );
    assert!(
        matches!(&inlines[2], Inline::Span(attr, children) if attr.classes == ["Missing"] && children == &[Inline::Str("plain".into())])
    );
}

#[test]
fn same_office_text_subtree_maps_in_flat_and_odt_wrappers() {
    let doc = read(CONTENT.as_bytes());
    let subtree = r#"<office:text xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><text:p>same</text:p></office:text>"#;
    let flat = format!(
        r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body>{subtree}</office:body></office:document-content>"#
    );
    let wrapped = read(flat.as_bytes());
    assert_eq!(doc.blocks.len(), 1);
    assert_eq!(
        wrapped.blocks,
        vec![Block::Para(vec![Inline::Str("same".into())])]
    );
    assert!(emit_content(&wrapped).contains("same"));
}

#[test]
fn alternate_namespace_prefixes_are_resolved_by_namespace_uri() {
    let xml = r#"<o:document-content xmlns:o="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:t="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><o:body><o:text><t:p>prefix independent</t:p></o:text></o:body></o:document-content>"#;
    assert_eq!(
        read(xml.as_bytes()).blocks,
        vec![Block::Para(vec![Inline::Str("prefix independent".into())])]
    );
}

#[test]
fn list_styles_define_numbering_format_and_start_value() {
    let xml = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"><office:automatic-styles><text:list-style style:name="roman"><text:list-level-style-number text:level="1" style:num-format="i" style:num-suffix=")"/></text:list-style></office:automatic-styles><office:body><office:text><text:list text:style-name="roman" text:start-value="4"><text:list-item><text:p>four</text:p></text:list-item></text:list></office:text></office:body></office:document-content>"#;
    assert!(matches!(
        &read(xml.as_bytes()).blocks[0],
        Block::OrderedList(attributes, items)
            if attributes.start == 4
                && attributes.style == folio_core::model::ListNumberStyle::LowerRoman
                && attributes.delimiter == folio_core::model::ListNumberDelimiter::OneParen
                && items.len() == 1
    ));
}

#[test]
fn table_headers_cells_and_spans_are_mapped() {
    let xml = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"><office:body><office:text><table:table><table:table-header-rows><table:table-row><table:table-cell table:number-columns-spanned="2"><text:p>head</text:p></table:table-cell></table:table-row></table:table-header-rows><table:table-rows><table:table-row><table:table-cell table:number-rows-spanned="3"><text:p>body</text:p></table:table-cell></table:table-row></table:table-rows></table:table></office:text></office:body></office:document-content>"#;
    let Block::Table(table) = &read(xml.as_bytes()).blocks[0] else {
        panic!("expected table")
    };
    assert_eq!(table.head.rows.len(), 1);
    assert_eq!(table.head.rows[0].cells[0].column_span, 2);
    assert_eq!(table.bodies[0].body_rows[0].cells[0].row_span, 3);
}
