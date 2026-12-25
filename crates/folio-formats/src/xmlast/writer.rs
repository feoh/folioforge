//! Writer for Pandoc's XML rendering of the document model.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::xml_doc::haskell_double;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Citation, CitationMode, Document, Inline, ListNumberDelimiter,
    ListNumberStyle, MathType, MetaValue, QuoteType, Row, Table,
};
use folio_core::resource::ConversionContext;

pub struct XmlAstWriter;

impl Writer for XmlAstWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut xml = Xml::default();
        if options.standalone {
            xml.document(document);
            xml.output.push('\n');
        } else {
            for block in &document.blocks {
                xml.block(block);
            }
            xml.output.push('\n');
        }
        sink.write_main(xml.output.as_bytes())
            .map_err(|e| FormatError::new("xml", format!("failed writing output: {e}")))
    }
}

type Attributes = Vec<(String, String)>;

fn pair(name: &str, value: impl Into<String>) -> (String, String) {
    (name.into(), value.into())
}

fn identity(attr: &Attr) -> Attributes {
    let mut attributes = Vec::new();
    if !attr.identifier.is_empty() {
        attributes.push(pair("id", attr.identifier.as_str()));
    }
    let classes = attr.classes.join(" ");
    if !classes.is_empty() {
        attributes.push(pair("class", classes));
    }
    attributes
}

fn attributes(attr: &Attr) -> Attributes {
    let mut attributes = identity(attr);
    attributes.extend(attr.key_values.iter().cloned());
    attributes
}

#[derive(Default)]
struct Xml {
    output: String,
    /// Nesting of the elements whose children go on their own lines.
    depth: usize,
}

impl Xml {
    fn document(&mut self, document: &Document) {
        let version = document
            .api_version
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        self.output
            .push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        self.lines(
            "Pandoc",
            &[pair("api-version", version)],
            2,
            |xml, index| {
                if index == 0 {
                    let entries: Vec<_> = document.metadata.iter().collect();
                    xml.lines("meta", &[], entries.len(), |xml, index| {
                        let (key, value) = entries[index];
                        xml.metadata_entry(key, value);
                    });
                } else {
                    xml.block_lines("blocks", &[], &document.blocks);
                }
            },
        );
    }

    fn metadata_entry(&mut self, key: &str, value: &MetaValue) {
        self.lines("entry", &[pair("key", key)], 1, |xml, _| {
            xml.metadata(value);
        });
    }

    fn metadata(&mut self, value: &MetaValue) {
        match value {
            MetaValue::Map(map) => {
                let entries: Vec<_> = map.iter().collect();
                self.lines("MetaMap", &[], entries.len(), |xml, index| {
                    let (key, value) = entries[index];
                    xml.metadata_entry(key, value);
                });
            }
            MetaValue::List(values) => {
                self.lines("MetaList", &[], values.len(), |xml, index| {
                    xml.metadata(&values[index]);
                });
            }
            MetaValue::Bool(value) => self.empty("MetaBool", &[pair("value", value.to_string())]),
            MetaValue::String(value) => self.text_element("MetaString", &[], value),
            MetaValue::Inlines(inlines) => self.inline_element("MetaInlines", &[], inlines),
            MetaValue::Blocks(blocks) => self.block_lines("MetaBlocks", &[], blocks),
        }
    }

    fn start(&mut self, name: &str, attributes: &[(String, String)]) {
        self.output.push('<');
        self.output.push_str(name);
        for (name, value) in attributes {
            if name.is_empty() {
                continue;
            }
            self.output.push(' ');
            self.output.push_str(&attribute_name(name));
            self.output.push_str("=\"");
            self.escape(value);
            self.output.push('"');
        }
    }

    fn end(&mut self, name: &str) {
        self.output.push_str("</");
        self.output.push_str(name);
        self.output.push('>');
    }

    fn empty(&mut self, name: &str, attributes: &[(String, String)]) {
        self.start(name, attributes);
        self.output.push_str(" />");
    }

    fn empty_text_attribute(&mut self, name: &str, attribute: &str, text: &str) {
        self.output.push('<');
        self.output.push_str(name);
        self.output.push(' ');
        self.output.push_str(attribute);
        self.output.push_str("=\"");
        self.escape_text(text);
        self.output.push_str("\" />");
    }

    fn text_element(&mut self, name: &str, attributes: &[(String, String)], text: &str) {
        self.start(name, attributes);
        self.output.push('>');
        self.escape_text(text);
        self.end(name);
    }

    fn escape(&mut self, text: &str) {
        for character in crate::xml_doc::escape(text).chars() {
            match character {
                '\'' => self.output.push_str("&#39;"),
                other => self.output.push(other),
            }
        }
    }

    fn escape_text(&mut self, text: &str) {
        for character in crate::xml_doc::escape_text(text).chars() {
            match character {
                '\'' => self.output.push_str("&#39;"),
                other => self.output.push(other),
            }
        }
    }

    /// An element with each of its `count` children on an indented line.
    fn lines(
        &mut self,
        name: &str,
        attributes: &[(String, String)],
        count: usize,
        child: impl Fn(&mut Self, usize),
    ) {
        if count == 0 {
            self.empty(name, attributes);
            return;
        }
        self.start(name, attributes);
        self.output.push('>');
        self.depth += 1;
        for index in 0..count {
            self.new_line();
            child(self, index);
        }
        self.depth -= 1;
        self.new_line();
        self.end(name);
    }

    fn new_line(&mut self) {
        self.output.push('\n');
        self.output.extend(std::iter::repeat_n("  ", self.depth));
    }

    fn block_lines(&mut self, name: &str, attributes: &[(String, String)], blocks: &[Block]) {
        self.lines(name, attributes, blocks.len(), |xml, index| {
            xml.block(&blocks[index]);
        });
    }

    fn inline_element(&mut self, name: &str, attributes: &[(String, String)], inlines: &[Inline]) {
        if inlines.is_empty() {
            self.empty(name, attributes);
            return;
        }
        self.start(name, attributes);
        self.output.push('>');
        self.inlines(inlines);
        self.end(name);
    }

    fn block(&mut self, block: &Block) {
        match block {
            Block::Plain(inlines) => self.inline_element("Plain", &[], inlines),
            Block::Para(inlines) => self.inline_element("Para", &[], inlines),
            Block::LineBlock(lines) => self.lines("LineBlock", &[], lines.len(), |xml, index| {
                xml.inline_element("line", &[], &lines[index]);
            }),
            Block::CodeBlock(attr, code) => {
                self.text_element("CodeBlock", &attributes(attr), code);
            }
            Block::RawBlock(format, markup) => {
                self.text_element("RawBlock", &[pair("format", format.as_str())], markup);
            }
            Block::BlockQuote(children) => self.block_lines("BlockQuote", &[], children),
            Block::OrderedList(style, items) => {
                let attributes = [
                    pair("start", style.start.to_string()),
                    pair("number-style", number_style(style.style)),
                    pair("number-delim", number_delimiter(style.delimiter)),
                ];
                self.items("OrderedList", &attributes, items);
            }
            Block::BulletList(items) => self.items("BulletList", &[], items),
            Block::DefinitionList(items) => {
                self.lines("DefinitionList", &[], items.len(), |xml, index| {
                    let (term, definitions) = &items[index];
                    xml.lines("item", &[], definitions.len() + 1, |xml, index| match index
                        .checked_sub(1)
                    {
                        None => xml.inline_element("term", &[], term),
                        Some(index) => xml.block_lines("def", &[], &definitions[index]),
                    });
                });
            }
            Block::Header(level, attr, title) => {
                let mut attributes = attributes(attr);
                attributes.push(pair("level", level.to_string()));
                self.inline_element("Header", &attributes, title);
            }
            Block::HorizontalRule => self.empty("HorizontalRule", &[]),
            Block::Table(table) => self.table(table),
            Block::Figure(attr, caption, content) => {
                self.lines(
                    "Figure",
                    &attributes(attr),
                    content.len() + 1,
                    |xml, index| match index.checked_sub(1) {
                        None => xml.caption(caption),
                        Some(index) => xml.block(&content[index]),
                    },
                );
            }
            Block::Div(attr, children) => self.block_lines("Div", &attributes(attr), children),
        }
    }

    fn items(&mut self, name: &str, attributes: &[(String, String)], items: &[Vec<Block>]) {
        self.lines(name, attributes, items.len(), |xml, index| {
            xml.block_lines("item", &[], &items[index]);
        });
    }

    fn caption(&mut self, caption: &Caption) {
        let offset = usize::from(caption.short.is_some());
        self.lines(
            "Caption",
            &[],
            offset + caption.long.len(),
            |xml, index| match (&caption.short, index) {
                (Some(short), 0) => xml.inline_element("ShortCaption", &[], short),
                _ => xml.block(&caption.long[index - offset]),
            },
        );
    }

    fn table(&mut self, table: &Table) {
        let bodies = table.bodies.len();
        self.lines(
            "Table",
            &attributes(&table.attr),
            bodies + 4,
            |xml, index| match index {
                0 => xml.caption(&table.caption),
                1 => xml.lines("colspecs", &[], table.columns.len(), |xml, index| {
                    let column = &table.columns[index];
                    let width = column.width.map_or_else(|| "0".into(), haskell_double);
                    xml.empty(
                        "ColSpec",
                        &[
                            pair("alignment", alignment(column.alignment)),
                            pair("col-width", width),
                        ],
                    );
                }),
                2 => xml.rows("TableHead", &attributes(&table.head.attr), &table.head.rows),
                index if index == bodies + 3 => {
                    xml.rows("TableFoot", &attributes(&table.foot.attr), &table.foot.rows);
                }
                index => {
                    let body = &table.bodies[index - 3];
                    let mut attributes = identity(&body.attr);
                    attributes.push(pair("row-head-columns", body.row_head_columns.to_string()));
                    attributes.extend(body.attr.key_values.iter().cloned());
                    xml.lines("TableBody", &attributes, 2, |xml, index| {
                        if index == 0 {
                            xml.rows("header", &[], &body.intermediate_head);
                        } else {
                            xml.rows("body", &[], &body.body_rows);
                        }
                    });
                }
            },
        );
    }

    fn rows(&mut self, name: &str, row_attributes: &[(String, String)], rows: &[Row]) {
        self.lines(name, row_attributes, rows.len(), |xml, index| {
            let row = &rows[index];
            xml.lines(
                "Row",
                &attributes(&row.attr),
                row.cells.len(),
                |xml, index| {
                    let cell = &row.cells[index];
                    let mut attributes = identity(&cell.attr);
                    for (name, span) in
                        [("col-span", cell.column_span), ("row-span", cell.row_span)]
                    {
                        if span != 1 {
                            attributes.push(pair(name, span.to_string()));
                        }
                    }
                    attributes.push(pair("alignment", alignment(cell.alignment)));
                    attributes.extend(cell.attr.key_values.iter().cloned());
                    xml.block_lines("Cell", &attributes, &cell.blocks);
                },
            );
        });
    }

    /// Inlines as mixed content. White space and strings become elements
    /// where plain text would not be read back as the same inlines.
    fn inlines(&mut self, inlines: &[Inline]) {
        let is_break =
            |inline: Option<&Inline>| matches!(inline, Some(Inline::Space | Inline::SoftBreak));
        let mut index = 0;
        let mut after_text = false;
        while let Some(inline) = inlines.get(index) {
            let previous = index.checked_sub(1).and_then(|index| inlines.get(index));
            let next = inlines.get(index + 1);
            let mut wrote_text = false;
            match inline {
                Inline::Space => {
                    let count = inlines[index..]
                        .iter()
                        .take_while(|inline| **inline == Inline::Space)
                        .count();
                    if count > 1 {
                        self.empty("Space", &[pair("count", count.to_string())]);
                        index += count - 1;
                    } else if previous.is_none()
                        || next.is_none()
                        || is_break(previous)
                        || is_break(next)
                        || matches!(next, Some(Inline::Str(text)) if text.starts_with('\n'))
                    {
                        self.empty("Space", &[]);
                    } else {
                        self.output.push(' ');
                    }
                }
                Inline::SoftBreak => {
                    if is_break(previous) || is_break(next) {
                        self.empty("SoftBreak", &[]);
                    } else {
                        self.new_line();
                    }
                }
                // A newline-leading string after one whitespace token becomes explicit SoftBreaks.
                Inline::Str(text)
                    if is_break(previous)
                        && !matches!(
                            previous,
                            Some(Inline::Space) if index >= 2 && matches!(inlines.get(index - 2), Some(Inline::Space))
                        )
                        && text.starts_with('\n') =>
                {
                    let breaks = text
                        .chars()
                        .take_while(|character| *character == '\n')
                        .count();
                    for _ in 0..breaks {
                        self.empty("SoftBreak", &[]);
                    }
                    let text = &text[breaks..];
                    if text.is_empty() {
                        wrote_text = true;
                    } else if after_text || text.contains(' ') {
                        self.empty_text_attribute("Str", "content", text);
                    } else {
                        self.escape_text(text);
                        wrote_text = true;
                    }
                }
                Inline::Str(text) => {
                    if text.is_empty() {
                        self.empty("Str", &[]);
                    } else if after_text || text.contains(' ') {
                        self.empty_text_attribute("Str", "content", text);
                    } else {
                        self.escape_text(text);
                        wrote_text = true;
                    }
                }
                other => self.inline(other),
            }
            after_text = wrote_text;
            index += 1;
        }
    }

    fn inline(&mut self, inline: &Inline) {
        match inline {
            Inline::Space | Inline::SoftBreak | Inline::Str(_) => {
                self.inlines(std::slice::from_ref(inline));
            }
            Inline::LineBreak => self.empty("LineBreak", &[]),
            Inline::Emph(children) => self.inline_element("Emph", &[], children),
            Inline::Underline(children) => self.inline_element("Underline", &[], children),
            Inline::Strong(children) => self.inline_element("Strong", &[], children),
            Inline::Strikeout(children) => self.inline_element("Strikeout", &[], children),
            Inline::Superscript(children) => self.inline_element("Superscript", &[], children),
            Inline::Subscript(children) => self.inline_element("Subscript", &[], children),
            Inline::SmallCaps(children) => self.inline_element("SmallCaps", &[], children),
            Inline::Quoted(kind, children) => {
                let kind = match kind {
                    QuoteType::SingleQuote => "SingleQuote",
                    QuoteType::DoubleQuote => "DoubleQuote",
                };
                self.inline_element("Quoted", &[pair("quote-type", kind)], children);
            }
            Inline::Cite(citations, children) => {
                self.start("Cite", &[]);
                self.output.push('>');
                self.lines("citations", &[], citations.len(), |xml, index| {
                    xml.citation(&citations[index]);
                });
                self.inlines(children);
                self.end("Cite");
            }
            Inline::Code(attr, code) => self.text_element("Code", &attributes(attr), code),
            Inline::Math(kind, source) => {
                let kind = match kind {
                    MathType::InlineMath => "InlineMath",
                    MathType::DisplayMath => "DisplayMath",
                };
                self.text_element("Math", &[pair("math-type", kind)], source);
            }
            Inline::RawInline(format, markup) => {
                self.text_element("RawInline", &[pair("format", format.as_str())], markup);
            }
            Inline::Link(attr, children, target) | Inline::Image(attr, children, target) => {
                let (name, address) = match inline {
                    Inline::Link(..) => ("Link", "href"),
                    _ => ("Image", "src"),
                };
                let mut attributes = attributes(attr);
                for (name, value) in [(address, &target.url), ("title", &target.title)] {
                    if !value.is_empty() {
                        attributes.push(pair(name, value.as_str()));
                    }
                }
                self.inline_element(name, &attributes, children);
            }
            Inline::Note(blocks) => self.block_lines("Note", &[], blocks),
            Inline::Span(attr, children) => {
                self.inline_element("Span", &attributes(attr), children);
            }
        }
    }

    fn citation(&mut self, citation: &Citation) {
        let mode = match citation.mode {
            CitationMode::AuthorInText => "AuthorInText",
            CitationMode::SuppressAuthor => "SuppressAuthor",
            CitationMode::NormalCitation => "NormalCitation",
        };
        let attributes = [
            pair("id", citation.id.as_str()),
            pair("mode", mode),
            pair("note-num", citation.note_number.to_string()),
            pair("hash", citation.hash.to_string()),
        ];
        let affixes: Vec<_> = [("prefix", &citation.prefix), ("suffix", &citation.suffix)]
            .into_iter()
            .filter(|(_, inlines)| !inlines.is_empty())
            .collect();
        self.lines("Citation", &attributes, affixes.len(), |xml, index| {
            let (name, inlines) = affixes[index];
            xml.inline_element(name, &[], inlines);
        });
    }
}

/// An attribute name in which colons and characters that XML does not allow
/// are written as `_xHHHH_`.
fn attribute_name(name: &str) -> String {
    let mut output = String::with_capacity(name.len());
    for (index, character) in name.chars().enumerate() {
        if is_name_start(character) || index > 0 && is_name_character(character) {
            output.push(character);
        } else {
            output.push_str(&format!("_x{:04X}_", u32::from(character)));
        }
    }
    output
}

fn is_name_start(character: char) -> bool {
    matches!(
        character,
        'A'..='Z'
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

fn is_name_character(character: char) -> bool {
    is_name_start(character)
        || matches!(
            character,
            '-' | '.' | '0'..='9' | '\u{B7}' | '\u{0300}'..='\u{036F}' | '\u{203F}'..='\u{2040}'
        )
}

fn number_style(style: ListNumberStyle) -> &'static str {
    match style {
        ListNumberStyle::DefaultStyle => "DefaultStyle",
        ListNumberStyle::Example => "Example",
        ListNumberStyle::Decimal => "Decimal",
        ListNumberStyle::LowerRoman => "LowerRoman",
        ListNumberStyle::UpperRoman => "UpperRoman",
        ListNumberStyle::LowerAlpha => "LowerAlpha",
        ListNumberStyle::UpperAlpha => "UpperAlpha",
    }
}

fn number_delimiter(delimiter: ListNumberDelimiter) -> &'static str {
    match delimiter {
        ListNumberDelimiter::DefaultDelim => "DefaultDelim",
        ListNumberDelimiter::Period => "Period",
        ListNumberDelimiter::OneParen => "OneParen",
        ListNumberDelimiter::TwoParens => "TwoParens",
    }
}

fn alignment(alignment: Alignment) -> &'static str {
    match alignment {
        Alignment::Default => "AlignDefault",
        Alignment::Left => "AlignLeft",
        Alignment::Right => "AlignRight",
        Alignment::Center => "AlignCenter",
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
        assert_eq!(write_xml(&Document::empty(), false).unwrap(), b"\n");
        assert_eq!(
            String::from_utf8(write_xml(&Document::empty(), true).unwrap()).unwrap(),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Pandoc api-version=\"\">\n  <meta />\n  <blocks />\n</Pandoc>\n"
        );
    }

    #[test]
    fn escapes_attribute_names_and_drops_forbidden_characters() {
        let mut document = Document::empty();
        let mut attr = Attr::empty();
        attr.key_values.push(("bad name".into(), "a\u{1}b".into()));
        attr.key_values.push(("x\"/><y".into(), "v".into()));
        document.blocks = vec![Block::Header(1, attr, vec![Inline::Str("t\u{1}".into())])];
        assert_eq!(
            String::from_utf8(write_xml(&document, false).unwrap()).unwrap(),
            "<Header bad_x0020_name=\"ab\" x_x0022__x002F__x003E__x003C_y=\"v\" level=\"1\">t</Header>\n"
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
