//! Native Pandoc XML AST writer.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::{model::*, resource::ConversionContext};
#[derive(Clone)]
struct N {
    tag: String,
    attrs: Vec<(String, String)>,
    kids: Vec<N>,
    text: Option<String>,
}
impl N {
    fn node(t: &str, k: Vec<N>) -> Self {
        Self {
            tag: t.into(),
            attrs: vec![],
            kids: k,
            text: None,
        }
    }
    fn t(t: &str, s: &str) -> Self {
        Self {
            tag: t.into(),
            attrs: vec![],
            kids: vec![],
            text: Some(s.into()),
        }
    }
    fn a(mut self, k: &str, v: impl Into<String>) -> Self {
        self.attrs.push((k.into(), v.into()));
        self
    }
}
fn xml_char(c: char) -> bool {
    matches!(c, '\u{9}' | '\u{A}' | '\u{D}' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}
fn xml_name_start(c: char) -> bool {
    matches!(
        c,
        ':' | 'A'..='Z'
            | '_'
            | 'a'..='z'
            | '\u{C0}'..='\u{D6}'
            | '\u{D8}'..='\u{F6}'
            | '\u{F8}'..='\u{2FF}'
            | '\u{370}'..='\u{37D}'
            | '\u{37F}'..='\u{1FFF}'
            | '\u{200C}'..='\u{200D}'
            | '\u{2070}'..='\u{218F}'
            | '\u{2C00}'..='\u{2FEF}'
            | '\u{3001}'..='\u{D7FF}'
            | '\u{F900}'..='\u{FDCF}'
            | '\u{FDF0}'..='\u{FFFD}'
            | '\u{10000}'..='\u{EFFFF}'
    )
}
fn xml_name_char(c: char) -> bool {
    xml_name_start(c)
        || matches!(
            c,
            '-' | '.'
                | '0'..='9'
                | '\u{B7}'
                | '\u{0300}'..='\u{036F}'
                | '\u{203F}'..='\u{2040}'
        )
}
fn validate_xml_nodes(nodes: &[N]) -> Result<(), FormatError> {
    fn valid_text(value: &str) -> Result<(), FormatError> {
        if let Some(character) = value.chars().find(|character| !xml_char(*character)) {
            return Err(FormatError::new(
                "xml",
                format!(
                    "XML AST contains forbidden XML 1.0 character U+{:04X}",
                    character as u32
                ),
            ));
        }
        Ok(())
    }
    for node in nodes {
        for (name, value) in &node.attrs {
            let mut chars = name.chars();
            if !chars.next().is_some_and(xml_name_start) || !chars.all(xml_name_char) {
                return Err(FormatError::new(
                    "xml",
                    format!("invalid XML attribute name {name:?}"),
                ));
            }
            valid_text(value)?;
        }
        if let Some(text) = &node.text {
            valid_text(text)?;
        }
        validate_xml_nodes(&node.kids)?;
    }
    Ok(())
}
fn esc(s: &str, o: &mut String, a: bool) {
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' if a => o.push_str("&quot;"),
            '\'' if a => o.push_str("&apos;"),
            _ => o.push(c),
        }
    }
}
fn emit(n: &N, o: &mut String, depth: usize) {
    if n.tag.is_empty() {
        if let Some(s) = &n.text {
            esc(s, o, false)
        } else {
            for x in &n.kids {
                emit(x, o, depth)
            }
        }
        return;
    }
    o.push('<');
    o.push_str(&n.tag);
    for (k, v) in &n.attrs {
        o.push(' ');
        o.push_str(k);
        o.push_str("=\"");
        esc(v, o, true);
        o.push('"')
    }
    if n.kids.is_empty() && n.text.as_deref().unwrap_or("").is_empty() {
        o.push_str(" />");
        return;
    }
    o.push('>');
    if let Some(s) = &n.text {
        esc(s, o, false)
    }
    let indent_depth = match n.tag.as_str() {
        "citations" | "Citation" => depth.saturating_sub(2),
        "Note" => depth.saturating_sub(1),
        _ => depth,
    };
    let pretty = matches!(
        n.tag.as_str(),
        "Pandoc"
            | "meta"
            | "blocks"
            | "entry"
            | "MetaMap"
            | "MetaList"
            | "MetaBlocks"
            | "LineBlock"
            | "Div"
            | "BlockQuote"
            | "OrderedList"
            | "BulletList"
            | "DefinitionList"
            | "item"
            | "def"
            | "citations"
            | "Table"
            | "colspecs"
            | "TableHead"
            | "TableBody"
            | "header"
            | "body"
            | "TableFoot"
            | "Row"
            | "Cell"
            | "Figure"
            | "Note"
            | "Citation"
            | "Caption"
            | "long"
    ) && n.kids.iter().all(|child| !child.tag.is_empty());
    for x in &n.kids {
        if pretty {
            o.push('\n');
            o.push_str(&"  ".repeat(indent_depth + 1));
        }
        emit(x, o, depth + 1)
    }
    if pretty {
        o.push('\n');
        o.push_str(&"  ".repeat(indent_depth));
    }
    o.push_str("</");
    o.push_str(&n.tag);
    o.push('>')
}
fn at(mut n: N, a: &Attr) -> N {
    if !a.identifier.is_empty() {
        n.attrs.push(("id".into(), a.identifier.clone()))
    }
    if !a.classes.is_empty() {
        n.attrs.push(("class".into(), a.classes.join(" ")))
    }
    for (k, v) in &a.key_values {
        n.attrs.push((k.clone(), v.clone()))
    }
    n
}
fn is(xs: &[Inline]) -> Vec<N> {
    let mut nodes: Vec<N> = Vec::new();
    for x in xs {
        if matches!(x, Inline::Space) {
            if let Some(previous) = nodes.last_mut() {
                if previous.tag.is_empty() {
                    if let Some(text) = previous.text.as_mut() {
                        text.push(' ');
                        continue;
                    }
                }
            }
            nodes.push(N::t("Space", ""));
            continue;
        }
        let node = match x {
            Inline::Space => unreachable!("handled above"),
            Inline::Str(s) => {
                if s.chars().any(char::is_whitespace) {
                    N::t("Str", "").a("content", s)
                } else {
                    N::t("", s)
                }
            }
            Inline::Emph(v) => N::node("Emph", is(v)),
            Inline::Underline(v) => N::node("Underline", is(v)),
            Inline::Strong(v) => N::node("Strong", is(v)),
            Inline::Strikeout(v) => N::node("Strikeout", is(v)),
            Inline::Superscript(v) => N::node("Superscript", is(v)),
            Inline::Subscript(v) => N::node("Subscript", is(v)),
            Inline::SmallCaps(v) => N::node("SmallCaps", is(v)),
            Inline::Quoted(q, v) => N::node("Quoted", is(v)).a(
                "quote-type",
                if *q == QuoteType::SingleQuote {
                    "SingleQuote"
                } else {
                    "DoubleQuote"
                },
            ),
            Inline::Code(a, s) => at(N::t("Code", s), a),
            Inline::SoftBreak => N::t("SoftBreak", ""),
            Inline::LineBreak => N::t("LineBreak", ""),
            Inline::Math(t, s) => N::t("Math", s).a(
                "math-type",
                if *t == MathType::InlineMath {
                    "InlineMath"
                } else {
                    "DisplayMath"
                },
            ),
            Inline::RawInline(f, s) => N::t("RawInline", s).a("format", f),
            Inline::Link(a, v, t) => {
                let mut n = at(N::node("Link", is(v)), a).a("href", &t.url);
                if !t.title.is_empty() {
                    n = n.a("title", &t.title)
                }
                n
            }
            Inline::Image(a, v, t) => {
                let mut n = at(N::node("Image", is(v)), a).a("src", &t.url);
                if !t.title.is_empty() {
                    n = n.a("title", &t.title)
                }
                n
            }
            Inline::Note(b) => N::node("Note", bs(b)),
            Inline::Span(a, v) => at(N::node("Span", is(v)), a),
            Inline::Cite(cs, v) => N::node(
                "Cite",
                vec![
                    N::node(
                        "citations",
                        cs.iter()
                            .map(|c| {
                                N::node(
                                    "Citation",
                                    vec![
                                        N::node("prefix", is(&c.prefix)),
                                        N::node("suffix", is(&c.suffix)),
                                    ],
                                )
                                .a("id", &c.id)
                                .a(
                                    "mode",
                                    match c.mode {
                                        CitationMode::AuthorInText => "AuthorInText",
                                        CitationMode::SuppressAuthor => "SuppressAuthor",
                                        CitationMode::NormalCitation => "NormalCitation",
                                    },
                                )
                                .a("note-num", c.note_number.to_string())
                                .a("hash", c.hash.to_string())
                            })
                            .collect(),
                    ),
                    N::node("", is(v)),
                ],
            ),
        };
        nodes.push(node);
    }
    nodes
}
fn sty(s: ListNumberStyle) -> &'static str {
    match s {
        ListNumberStyle::DefaultStyle => "DefaultStyle",
        ListNumberStyle::Example => "Example",
        ListNumberStyle::Decimal => "Decimal",
        ListNumberStyle::LowerRoman => "LowerRoman",
        ListNumberStyle::UpperRoman => "UpperRoman",
        ListNumberStyle::LowerAlpha => "LowerAlpha",
        ListNumberStyle::UpperAlpha => "UpperAlpha",
    }
}
fn dlim(s: ListNumberDelimiter) -> &'static str {
    match s {
        ListNumberDelimiter::DefaultDelim => "DefaultDelim",
        ListNumberDelimiter::Period => "Period",
        ListNumberDelimiter::OneParen => "OneParen",
        ListNumberDelimiter::TwoParens => "TwoParens",
    }
}
fn bs(xs: &[Block]) -> Vec<N> {
    xs.iter()
        .map(|b| match b {
            Block::Plain(x) => N::node("Plain", is(x)),
            Block::Para(x) => N::node("Para", is(x)),
            Block::LineBlock(ls) => N::node(
                "LineBlock",
                ls.iter().map(|l| N::node("line", is(l))).collect(),
            ),
            Block::CodeBlock(a, s) => at(N::t("CodeBlock", s), a),
            Block::RawBlock(f, s) => N::t("RawBlock", s).a("format", f),
            Block::BlockQuote(b) => N::node("BlockQuote", bs(b)),
            Block::OrderedList(a, it) => N::node(
                "OrderedList",
                it.iter().map(|i| N::node("item", bs(i))).collect(),
            )
            .a("start", a.start.to_string())
            .a("number-style", sty(a.style))
            .a("number-delim", dlim(a.delimiter)),
            Block::BulletList(it) => N::node(
                "BulletList",
                it.iter().map(|i| N::node("item", bs(i))).collect(),
            ),
            Block::DefinitionList(ds) => N::node(
                "DefinitionList",
                ds.iter()
                    .map(|(term, defs)| {
                        N::node(
                            "item",
                            std::iter::once(N::node("term", is(term)))
                                .chain(defs.iter().map(|d| N::node("def", bs(d))))
                                .collect(),
                        )
                    })
                    .collect(),
            ),
            Block::Header(l, a, x) => at(N::node("Header", is(x)), a).a("level", l.to_string()),
            Block::HorizontalRule => N::t("HorizontalRule", ""),
            Block::Div(a, b) => at(N::node("Div", bs(b)), a),
            Block::Table(table) => table_node(table),
            Block::Figure(attr, caption, blocks) => {
                at(N::node("Figure", caption_nodes(caption, bs(blocks))), attr)
            }
        })
        .collect()
}
fn alignment(alignment: Alignment) -> &'static str {
    match alignment {
        Alignment::Default => "AlignDefault",
        Alignment::Left => "AlignLeft",
        Alignment::Right => "AlignRight",
        Alignment::Center => "AlignCenter",
    }
}
fn caption_nodes(caption: &Caption, mut blocks: Vec<N>) -> Vec<N> {
    let mut caption_node = N::node("Caption", Vec::new());
    if let Some(short) = &caption.short {
        caption_node.kids.push(N::node("ShortCaption", is(short)));
    }
    caption_node.kids.extend(bs(&caption.long));
    let mut children = vec![caption_node];
    children.append(&mut blocks);
    children
}
fn row_node(row: &Row) -> N {
    at(
        N::node(
            "Row",
            row.cells
                .iter()
                .map(|cell| {
                    let mut node = N::node("Cell", bs(&cell.blocks));
                    if cell.row_span != 1 {
                        node = node.a("row-span", cell.row_span.to_string());
                    }
                    if cell.column_span != 1 {
                        node = node.a("col-span", cell.column_span.to_string());
                    }
                    at(node.a("alignment", alignment(cell.alignment)), &cell.attr)
                })
                .collect(),
        ),
        &row.attr,
    )
}
fn rows_node(tag: &str, attr: &Attr, rows: &[Row]) -> N {
    at(N::node(tag, rows.iter().map(row_node).collect()), attr)
}
fn table_node(table: &Table) -> N {
    let mut children = caption_nodes(&table.caption, Vec::new());
    children.push(N::node(
        "colspecs",
        table
            .columns
            .iter()
            .map(|column| {
                N::node("ColSpec", Vec::new())
                    .a("alignment", alignment(column.alignment))
                    .a("col-width", column.width.unwrap_or(0.0).to_string())
            })
            .collect(),
    ));
    children.push(rows_node("TableHead", &table.head.attr, &table.head.rows));
    for body in &table.bodies {
        children.push(at(
            N::node(
                "TableBody",
                vec![
                    N::node(
                        "header",
                        body.intermediate_head.iter().map(row_node).collect(),
                    ),
                    N::node("body", body.body_rows.iter().map(row_node).collect()),
                ],
            )
            .a("row-head-columns", body.row_head_columns.to_string()),
            &body.attr,
        ));
    }
    children.push(rows_node("TableFoot", &table.foot.attr, &table.foot.rows));
    at(N::node("Table", children), &table.attr)
}
fn meta(v: &MetaValue) -> N {
    match v {
        MetaValue::Map(m) => N::node(
            "MetaMap",
            m.iter()
                .map(|(k, v)| N::node("entry", vec![meta(v)]).a("key", k))
                .collect(),
        ),
        MetaValue::List(v) => N::node("MetaList", v.iter().map(meta).collect()),
        MetaValue::Bool(v) => N::t("MetaBool", "").a("value", if *v { "true" } else { "false" }),
        MetaValue::String(v) => N::t("MetaString", v),
        MetaValue::Inlines(v) => N::node("MetaInlines", is(v)),
        MetaValue::Blocks(v) => N::node("MetaBlocks", bs(v)),
    }
}
pub struct XmlAstWriter;
impl Writer for XmlAstWriter {
    fn write(
        &self,
        d: &Document,
        o: &FormatOptions,
        _: &mut ConversionContext,
        s: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let block_nodes = bs(&d.blocks);
        let mut out = String::new();
        if o.standalone {
            out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
            let metadata = d
                .metadata
                .iter()
                .map(|(key, value)| N::node("entry", vec![meta(value)]).a("key", key))
                .collect();
            let root = N::node(
                "Pandoc",
                vec![N::node("meta", metadata), N::node("blocks", block_nodes)],
            )
            .a(
                "api-version",
                d.api_version
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            );
            validate_xml_nodes(std::slice::from_ref(&root))?;
            emit(&root, &mut out, 0);
            out.push('\n');
        } else {
            validate_xml_nodes(&block_nodes)?;
            for b in &block_nodes {
                emit(b, &mut out, 0)
            }
            if !d.blocks.is_empty() {
                out.push('\n');
            }
        }
        s.write_main(out.as_bytes())
            .map_err(|e| FormatError::new("xml", format!("failed writing output: {e}")))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::BufferedOutput;
    use folio_core::resource::{ResourceOptions, ResourceQuotas};
    use std::path::PathBuf;
    fn write_xml(document: &Document, standalone: bool) -> Result<Vec<u8>, FormatError> {
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: PathBuf::from("."),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let mut output = BufferedOutput::default();
        XmlAstWriter
            .write(
                document,
                &FormatOptions {
                    standalone,
                    ..FormatOptions::default()
                },
                &mut context,
                &mut output,
            )
            .map(|()| output.main)
    }

    fn xml_events(source: &[u8]) -> Vec<String> {
        use quick_xml::Reader;
        use quick_xml::events::Event;

        fn start(
            event: &quick_xml::events::BytesStart<'_>,
            decoder: quick_xml::encoding::Decoder,
        ) -> String {
            let name = event.name();
            let mut attrs = event
                .attributes()
                .map(|attribute| {
                    let attribute = attribute.unwrap();
                    (
                        String::from_utf8(attribute.key.as_ref().to_vec()).unwrap(),
                        attribute
                            .decoded_and_normalized_value(
                                quick_xml::XmlVersion::Implicit1_0,
                                decoder,
                            )
                            .unwrap()
                            .into_owned(),
                    )
                })
                .collect::<Vec<_>>();
            attrs.sort();
            format!(
                "start:{}:{}",
                String::from_utf8(name.as_ref().to_vec()).unwrap(),
                attrs
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(";")
            )
        }

        let mut reader = Reader::from_reader(source);
        let mut events = Vec::new();
        loop {
            match reader.read_event().unwrap() {
                Event::Start(event) => events.push(start(&event, reader.decoder())),
                Event::Empty(event) => {
                    let name = String::from_utf8(event.name().as_ref().to_vec()).unwrap();
                    events.push(start(&event, reader.decoder()));
                    events.push(format!("end:{name}"));
                }
                Event::End(event) => events.push(format!(
                    "end:{}",
                    String::from_utf8(event.name().as_ref().to_vec()).unwrap()
                )),
                Event::Text(text) => {
                    let decoded = text.decode().unwrap();
                    let text = quick_xml::escape::unescape(&decoded).unwrap();
                    if !text.trim().is_empty() {
                        events.push(format!("text:{text}"));
                    }
                }
                Event::CData(text) => events.push(format!("text:{}", text.decode().unwrap())),
                Event::Eof => break,
                _ => {}
            }
        }
        events
    }

    #[test]
    fn all_constructor_document_matches_pinned_pandoc_xml() {
        let document = crate::json::decode(include_bytes!(
            "../../tests/fixtures/pandoc-1.23.1.2-all-constructors.json"
        ))
        .unwrap();
        let actual = write_xml(&document, true).unwrap();
        let expected = include_bytes!("../../tests/fixtures/xmlast/all-constructors.xml");
        assert_eq!(xml_events(&actual), xml_events(expected));
    }

    #[test]
    fn captioned_multi_body_table_and_figure_match_pinned_pandoc_xml() {
        let document = crate::json::decode(include_bytes!(
            "../../tests/compat/xmlast/writer/captioned-table-figure.json"
        ))
        .unwrap();
        let actual = write_xml(&document, false).unwrap();
        let expected =
            include_bytes!("../../tests/compat/xmlast/writer/captioned-table-figure.xml");
        assert_eq!(xml_events(&actual), xml_events(expected));
    }

    #[test]
    fn writes_all_modeled_constructors_and_empty_documents() {
        let document = crate::json::decode(include_bytes!(
            "../../tests/fixtures/pandoc-1.23.1.2-all-constructors.json"
        ))
        .unwrap();
        let xml = String::from_utf8(write_xml(&document, false).unwrap()).unwrap();
        for tag in [
            "<Plain>",
            "<Para>",
            "<Emph>",
            "<Quoted",
            "<Note>",
            "<DefinitionList>",
            "<Table",
            "<Figure",
            "<Caption",
            "<colspecs>",
            "<TableHead>",
            "<TableBody",
            "<TableFoot",
            "col-span=\"2\"",
            "row-span=\"2\"",
            "quote-type=\"DoubleQuote\"",
        ] {
            assert!(xml.contains(tag), "missing {tag} in XML output");
        }
        assert!(write_xml(&Document::empty(), false).unwrap().is_empty());
        assert_eq!(
            String::from_utf8(write_xml(&Document::empty(), true).unwrap()).unwrap(),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Pandoc api-version=\"\">\n  <meta />\n  <blocks />\n</Pandoc>\n"
        );
    }

    #[test]
    fn rejects_invalid_attribute_names_and_xml_10_forbidden_characters() {
        let mut document = Document::empty();
        for name in ["bad name", "safe\"/><Injected"] {
            let mut attr = Attr::empty();
            attr.key_values.push((name.into(), "value".into()));
            document.blocks = vec![Block::Header(1, attr, vec![Inline::Str("safe".into())])];
            assert!(
                write_xml(&document, false)
                    .unwrap_err()
                    .message
                    .contains("invalid XML attribute name")
            );
        }

        let mut attr = Attr::empty();
        attr.key_values
            .push(("data-safe".into(), "bad\u{1}value".into()));
        document.blocks = vec![Block::Div(attr, vec![])];
        assert!(
            write_xml(&document, false)
                .unwrap_err()
                .message
                .contains("forbidden XML 1.0 character U+0001")
        );

        document.blocks = vec![Block::Para(vec![Inline::Str("bad\u{1}text".into())])];
        assert!(
            write_xml(&document, false)
                .unwrap_err()
                .message
                .contains("forbidden XML 1.0 character U+0001")
        );
    }

    #[test]
    fn field_note_matches_oracle() {
        let d = crate::json::decode(include_bytes!(
            "../../tests/compat/xmlast/writer/field-note.json"
        ))
        .unwrap();
        let mut c = ConversionContext::new(ResourceOptions {
            input_base: PathBuf::from("."),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let mut out = BufferedOutput::default();
        XmlAstWriter
            .write(&d, &FormatOptions::default(), &mut c, &mut out)
            .unwrap();
        assert_eq!(
            out.main,
            include_bytes!("../../tests/compat/xmlast/writer/field-note.xml")
        );
    }
}
