//! InDesign ICML fragment writer.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, Table};
use folio_core::resource::ConversionContext;
use std::collections::{BTreeMap, BTreeSet};

pub struct IcmlWriter;

impl Writer for IcmlWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        let mut state = State {
            output: &mut output,
            hyperlink_id: 0,
            destination_ids: BTreeSet::new(),
            heading_keys: heading_keys(&document.blocks),
            links: Vec::new(),
            url_keys: BTreeMap::new(),
            paragraph_styles: BTreeSet::new(),
            character_styles: BTreeSet::new(),
        };
        for (index, block) in document.blocks.iter().enumerate() {
            if index > 0 {
                state.output.push_str("<Br />\n");
            }
            state.block(block)?;
        }
        if options.standalone {
            output = state.standalone_document();
        } else {
            let hyperlinks = state.hyperlink_elements();
            state.output.push_str(&hyperlinks);
        }
        if output.is_empty() {
            output.push('\n');
        }
        validate_xml_characters(&output)?;
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("icml", format!("failed writing output: {error}")))
    }
}

struct State<'a> {
    output: &'a mut String,
    hyperlink_id: usize,
    destination_ids: BTreeSet<String>,
    heading_keys: BTreeMap<String, usize>,
    links: Vec<Hyperlink>,
    url_keys: BTreeMap<String, usize>,
    paragraph_styles: BTreeSet<String>,
    character_styles: BTreeSet<String>,
}

#[derive(Clone)]
struct Hyperlink {
    source_id: usize,
    target: String,
    destination: String,
    destination_key: usize,
}

impl State<'_> {
    fn block(&mut self, block: &Block) -> Result<(), FormatError> {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                self.paragraph("ParagraphStyle/Paragraph", inlines, None)
            }
            Block::Header(level, attr, inlines) => {
                self.paragraph(
                    &format!("ParagraphStyle/Header{}", level.clamp(&1, &6)),
                    inlines,
                    Some(attr.identifier.as_str()),
                )?;
                Ok(())
            }
            Block::BlockQuote(blocks) | Block::Div(_, blocks) => {
                for block in blocks {
                    self.block(block)?;
                }
                Ok(())
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    self.paragraph("ParagraphStyle/Paragraph", line, None)?;
                }
                Ok(())
            }
            Block::Table(table) => self.table(table),
            Block::CodeBlock(_, text) => {
                self.paragraph("ParagraphStyle/Code", &[Inline::Str(text.clone())], None)
            }
            Block::RawBlock(format, text) if format == "icml" => {
                self.output.push_str(text);
                Ok(())
            }
            Block::RawBlock(_, _)
            | Block::HorizontalRule
            | Block::OrderedList(_, _)
            | Block::BulletList(_)
            | Block::DefinitionList(_)
            | Block::Figure(_, _, _) => Ok(()),
        }
    }
    fn paragraph(
        &mut self,
        style: &str,
        inlines: &[Inline],
        destination: Option<&str>,
    ) -> Result<(), FormatError> {
        self.paragraph_styles.insert(style.to_owned());
        self.output
            .push_str("<ParagraphStyleRange AppliedParagraphStyle=\"");
        xml_attr(style, self.output);
        self.output.push_str("\">\n");
        let mut chars = Vec::new();
        flatten(inlines, &mut chars);
        if chars.is_empty() {
            self.output.push_str("</ParagraphStyleRange>\n");
            return Ok(());
        }
        for (character_style, text, target) in chars {
            if character_style.is_empty() {
                continue;
            }
            if let Some(target) = target {
                self.hyperlink_id += 1;
                let (link_destination, destination_key, name) =
                    if let Some(fragment) = target.strip_prefix('#') {
                        if let Some(key) = self.heading_keys.get(fragment) {
                            (
                                format!("HyperlinkTextDestination/#{fragment}"),
                                *key,
                                target.clone(),
                            )
                        } else {
                            self.url_destination(&target)
                        }
                    } else {
                        self.url_destination(&target)
                    };
                self.links.push(Hyperlink {
                    source_id: self.hyperlink_id,
                    target: name,
                    destination: link_destination,
                    destination_key,
                });
                self.output.push_str(&format!(
                    "  <HyperlinkTextSource Self=\"htss-{}\" Name=\"\" Hidden=\"false\">\n",
                    self.hyperlink_id
                ));
                self.character_range(&character_style, &text, None, "    ")?;
                self.output.push_str("  </HyperlinkTextSource>\n");
            } else {
                self.character_range(&character_style, &text, destination, "  ")?;
            }
        }
        self.output.push_str("</ParagraphStyleRange>\n");
        Ok(())
    }
    fn character_range(
        &mut self,
        style: &str,
        text: &str,
        destination: Option<&str>,
        indent: &str,
    ) -> Result<(), FormatError> {
        self.character_styles.insert(style.to_owned());
        self.output.push_str(indent);
        self.output
            .push_str("<CharacterStyleRange AppliedCharacterStyle=\"");
        xml_attr(style, self.output);
        self.output.push_str("\">\n");
        if let Some(id) = destination.filter(|id| !id.is_empty()) {
            if self.destination_ids.insert(id.to_owned()) {
                self.output.push_str(indent);
                self.output
                    .push_str("  <HyperlinkTextDestination Self=\"HyperlinkTextDestination/#");
                xml_attr(id, self.output);
                self.output
                    .push_str("\" Name=\"Destination\" DestinationUniqueKey=\"");
                self.output
                    .push_str(&self.heading_keys.get(id).copied().unwrap_or(1).to_string());
                self.output.push_str("\" />\n");
            }
        }
        self.output.push_str(indent);
        self.output.push_str("  <Content>");
        xml_text(text, self.output);
        self.output.push_str("</Content>\n");
        self.output.push_str(indent);
        self.output.push_str("</CharacterStyleRange>\n");
        Ok(())
    }
    fn url_destination(&mut self, url: &str) -> (String, usize, String) {
        let key = *self.url_keys.entry(url.to_owned()).or_insert(1);
        (
            format!("HyperlinkURLDestination/{}", url_self(url)),
            key,
            url.to_owned(),
        )
    }

    fn standalone_document(&mut self) -> String {
        let content = std::mem::take(self.output);
        let mut result = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<?aid style=\"50\" type=\"snippet\" readerVersion=\"6.0\" featureSet=\"513\" product=\"8.0(370)\" ?>\n<?aid SnippetType=\"InCopyInterchange\"?>\n<Document DOMVersion=\"8.0\" Self=\"pandoc_doc\">\n",
        );
        result.push_str("<RootCharacterStyleGroup Self=\"pandoc_character_styles\">\n  <CharacterStyle Self=\"$ID/NormalCharacterStyle\" Name=\"Default\" />\n");
        for style in &self.character_styles {
            if style == "$ID/NormalCharacterStyle" {
                continue;
            }
            let name = style.strip_prefix("CharacterStyle/").unwrap_or(style);
            let font = match name {
                "Bold" => Some("Bold"),
                "Italic" => Some("Italic"),
                "Bold Italic" => Some("Bold Italic"),
                _ => None,
            };
            result.push_str("  <CharacterStyle Self=\"");
            xml_attr(style, &mut result);
            result.push_str("\" Name=\"");
            xml_attr(name, &mut result);
            result.push('"');
            if let Some(font) = font {
                result.push_str(" FontStyle=\"");
                result.push_str(font);
                result.push('"');
            }
            result.push_str("><Properties><BasedOn type=\"object\">$ID/NormalCharacterStyle</BasedOn></Properties></CharacterStyle>\n");
        }
        result.push_str("</RootCharacterStyleGroup>\n<RootParagraphStyleGroup Self=\"pandoc_paragraph_styles\">\n  <ParagraphStyle Self=\"$ID/NormalParagraphStyle\" Name=\"$ID/NormalParagraphStyle\" SpaceBefore=\"6\" SpaceAfter=\"6\"><Properties><TabList type=\"list\"><ListItem type=\"record\"><Alignment type=\"enumeration\">LeftAlign</Alignment><AlignmentCharacter type=\"string\">.</AlignmentCharacter><Leader type=\"string\"></Leader><Position type=\"unit\">10</Position></ListItem></TabList></Properties></ParagraphStyle>\n");
        for style in &self.paragraph_styles {
            let name = style.strip_prefix("ParagraphStyle/").unwrap_or(style);
            result.push_str("  <ParagraphStyle Self=\"");
            xml_attr(style, &mut result);
            result.push_str("\" Name=\"");
            xml_attr(name, &mut result);
            result.push_str("\" LeftIndent=\"0\"");
            if let Some(level) = name
                .strip_prefix("Header")
                .and_then(|level| level.parse::<usize>().ok())
            {
                let points = [36, 30, 24, 18, 14, 12]
                    .get(level.saturating_sub(1))
                    .copied()
                    .unwrap_or(12);
                result.push_str(&format!(" PointSize=\"{points}\""));
            }
            if name == "TablePar > TableHeader" {
                result.push_str(" FontStyle=\"Bold\"");
            }
            result.push_str("><Properties><BasedOn type=\"object\">$ID/NormalParagraphStyle</BasedOn></Properties></ParagraphStyle>\n");
        }
        result.push_str("</RootParagraphStyleGroup>\n<RootTableStyleGroup Self=\"pandoc_table_styles\"><TableStyle Self=\"TableStyle/Table\" Name=\"Table\" /></RootTableStyleGroup>\n<RootCellStyleGroup Self=\"pandoc_cell_styles\"><CellStyle Self=\"CellStyle/Cell\" AppliedParagraphStyle=\"ParagraphStyle/$ID/[No paragraph style]\" Name=\"Cell\" /></RootCellStyleGroup>\n<Story Self=\"pandoc_story\" TrackChanges=\"false\" StoryTitle=\"\" AppliedTOCStyle=\"n\" AppliedNamedGrid=\"n\"><StoryPreference OpticalMarginAlignment=\"true\" OpticalMarginSize=\"12\" />\n");
        result.push_str(
            "<!-- body needs to be non-indented, otherwise code blocks are indented too far -->\n",
        );
        result.push_str(&content);
        result.push_str("</Story>\n");
        result.push_str(&self.hyperlink_elements());
        result.push_str("</Document>\n");
        result
    }

    fn hyperlink_elements(&self) -> String {
        let mut result = String::new();
        let mut emitted_url_destinations = BTreeSet::new();
        for link in self.links.iter().rev() {
            if let Some((url, key)) = self.url_keys.iter().find(|(url, _)| {
                link.destination == format!("HyperlinkURLDestination/{}", url_self(url))
            }) {
                if emitted_url_destinations.insert(url.clone()) {
                    result.push_str("<HyperlinkURLDestination Self=\"");
                    xml_attr(
                        &format!("HyperlinkURLDestination/{}", url_self(url)),
                        &mut result,
                    );
                    result.push_str("\" Name=\"link\" DestinationURL=\"");
                    xml_attr(url, &mut result);
                    result.push_str(&format!("\" DestinationUniqueKey=\"{key}\" />\n"));
                }
            }
            result.push_str(&format!(
                "<Hyperlink Self=\"uf-{}\" Name=\"",
                link.source_id
            ));
            xml_attr(&link.target, &mut result);
            result.push_str(&format!("\" Source=\"htss-{}\" Visible=\"false\" DestinationUniqueKey=\"{}\"><Properties><BorderColor type=\"enumeration\">Black</BorderColor><Destination type=\"object\">", link.source_id, link.destination_key));
            xml_text(&link.destination, &mut result);
            result.push_str("</Destination></Properties></Hyperlink>\n");
        }
        result
    }

    fn table(&mut self, table: &Table) -> Result<(), FormatError> {
        self.paragraph_styles
            .insert("ParagraphStyle/TableCaption".to_owned());
        let rows: Vec<_> = table
            .head
            .rows
            .iter()
            .map(|row| (&row.cells, true))
            .chain(table.bodies.iter().flat_map(|body| {
                body.intermediate_head
                    .iter()
                    .chain(&body.body_rows)
                    .map(|row| (&row.cells, false))
            }))
            .chain(table.foot.rows.iter().map(|row| (&row.cells, false)))
            .collect();
        let columns = table.columns.len();
        let headers = table.head.rows.len();
        let body = rows.len().saturating_sub(headers);
        self.output.push_str(&format!("<Table AppliedTableStyle=\"TableStyle/Table\" HeaderRowCount=\"{headers}\" BodyRowCount=\"{body}\" ColumnCount=\"{columns}\">\n"));
        for column in 0..columns {
            self.output
                .push_str(&format!("  <Column Name=\"{column}\" />\n"));
        }
        for (row_index, (cells, header)) in rows.iter().enumerate() {
            for (column, cell) in cells.iter().enumerate() {
                self.output.push_str(&format!(
                    "  <Cell Name=\"{column}:{row_index}\" AppliedCellStyle=\"CellStyle/Cell\">\n"
                ));
                let style = if *header {
                    "ParagraphStyle/TablePar > TableHeader"
                } else {
                    "ParagraphStyle/TablePar"
                };
                for block in &cell.blocks {
                    match block {
                        Block::Para(inlines) | Block::Plain(inlines) => {
                            self.paragraph(style, inlines, None)?
                        }
                        _ => {}
                    }
                }
                self.output.push_str("  </Cell>\n");
            }
        }
        self.output.push_str("</Table>\n");
        if !table.caption.long.is_empty() {
            for block in &table.caption.long {
                match block {
                    Block::Para(inlines) | Block::Plain(inlines) => {
                        self.paragraph("ParagraphStyle/TableCaption", inlines, None)?
                    }
                    other => self.block(other)?,
                }
            }
        } else if let Some(short) = &table.caption.short {
            self.paragraph("ParagraphStyle/TableCaption", short, None)?;
        } else {
            self.output.push_str("<ParagraphStyleRange AppliedParagraphStyle=\"ParagraphStyle/TableCaption\">\n</ParagraphStyleRange>\n");
        }
        Ok(())
    }
}

fn flatten(inlines: &[Inline], result: &mut Vec<(String, String, Option<String>)>) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => push(result, "$ID/NormalCharacterStyle", text, None),
            Inline::Space => push(result, "$ID/NormalCharacterStyle", " ", None),
            Inline::SoftBreak | Inline::LineBreak => {
                push(result, "$ID/NormalCharacterStyle", " ", None)
            }
            Inline::Strong(children) => flatten_as(children, "CharacterStyle/Bold", result),
            Inline::Emph(children) => flatten_as(children, "CharacterStyle/Italic", result),
            Inline::Underline(children) => flatten_as(children, "CharacterStyle/Underline", result),
            Inline::Strikeout(children) => {
                flatten_as(children, "CharacterStyle/StrikeThrough", result)
            }
            Inline::Code(_, text) | Inline::Math(_, text) => {
                push(result, "CharacterStyle/Code", text, None)
            }
            Inline::Link(_, children, target) => {
                let mut nested = Vec::new();
                flatten(children, &mut nested);
                for (style, text, _) in nested {
                    push(
                        result,
                        "CharacterStyle/Link",
                        &text,
                        Some(target.url.clone()),
                    );
                    let _ = style;
                }
            }
            Inline::Span(attr, children) => {
                if let Some((_, style)) = attr
                    .key_values
                    .iter()
                    .find(|(key, _)| key == "custom-style")
                {
                    flatten_as(children, &format!("CharacterStyle/{style}"), result);
                } else {
                    flatten(children, result);
                }
            }
            Inline::Image(_, caption, _)
            | Inline::Quoted(_, caption)
            | Inline::SmallCaps(caption)
            | Inline::Superscript(caption)
            | Inline::Subscript(caption)
            | Inline::Cite(_, caption) => flatten(caption, result),
            Inline::Note(_) => (),
            Inline::RawInline(_, _) => result.push((String::new(), String::new(), None)),
        }
    }
}
fn flatten_as(
    children: &[Inline],
    style: &str,
    result: &mut Vec<(String, String, Option<String>)>,
) {
    let mut nested = Vec::new();
    flatten(children, &mut nested);
    for (nested_style, text, target) in nested {
        let combined = match (style, nested_style.as_str()) {
            ("CharacterStyle/Bold", "CharacterStyle/Italic")
            | ("CharacterStyle/Italic", "CharacterStyle/Bold") => {
                "CharacterStyle/Bold Italic".to_owned()
            }
            ("CharacterStyle/Bold", "CharacterStyle/Bold Italic")
            | ("CharacterStyle/Bold Italic", "CharacterStyle/Bold") => {
                "CharacterStyle/Bold Italic".to_owned()
            }
            ("CharacterStyle/Italic", "CharacterStyle/Bold Italic")
            | ("CharacterStyle/Bold Italic", "CharacterStyle/Italic") => {
                "CharacterStyle/Bold Italic".to_owned()
            }
            _ if nested_style == "$ID/NormalCharacterStyle" => style.to_owned(),
            _ if nested_style == style => style.to_owned(),
            _ => style.to_owned(),
        };
        push(result, &combined, &text, target);
    }
}
fn push(
    result: &mut Vec<(String, String, Option<String>)>,
    style: &str,
    text: &str,
    target: Option<String>,
) {
    if let Some(last) = result.last_mut() {
        if last.0 == style && last.2 == target {
            last.1.push_str(text);
            return;
        }
    }
    result.push((style.to_owned(), text.to_owned(), target));
}
fn heading_keys(blocks: &[Block]) -> BTreeMap<String, usize> {
    fn collect(blocks: &[Block], keys: &mut BTreeMap<String, usize>) {
        for block in blocks {
            match block {
                Block::Header(_, attr, _) if !attr.identifier.is_empty() => {
                    keys.entry(attr.identifier.clone()).or_insert(1);
                }
                Block::BlockQuote(children) | Block::Div(_, children) => collect(children, keys),
                Block::Table(table) => {
                    for row in table
                        .head
                        .rows
                        .iter()
                        .chain(table.bodies.iter().flat_map(|body| body.body_rows.iter()))
                        .chain(table.foot.rows.iter())
                    {
                        for cell in &row.cells {
                            collect(&cell.blocks, keys);
                        }
                    }
                }
                _ => (),
            }
        }
    }
    let mut keys = BTreeMap::new();
    collect(blocks, &mut keys);
    keys
}

// Preserve the URL spelling after the scheme delimiter so raw spaces and `%20` remain distinct.
fn url_self(url: &str) -> String {
    if let Some((scheme, remainder)) = url.split_once("://") {
        format!("{scheme}%3a//{remainder}")
    } else {
        url.to_owned()
    }
}

fn validate_xml_characters(value: &str) -> Result<(), FormatError> {
    if let Some(character) = value.chars().find(|character| {
        !matches!(
            *character as u32,
            0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
        )
    }) {
        return Err(FormatError::new(
            "icml",
            format!(
                "output contains XML 1.0-forbidden character U+{:04X}",
                character as u32
            ),
        ));
    }
    Ok(())
}

fn xml_text(value: &str, output: &mut String) {
    for ch in value.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            _ => output.push(ch),
        }
    }
}
fn xml_attr(value: &str, output: &mut String) {
    for ch in value.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&apos;"),
            _ => output.push(ch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::ArtifactSink;
    use std::io;

    #[derive(Default)]
    struct Sink {
        writes: usize,
    }

    impl ArtifactSink for Sink {
        fn write_main(&mut self, _bytes: &[u8]) -> io::Result<()> {
            self.writes += 1;
            Ok(())
        }

        fn write_named(&mut self, _name: &str, _bytes: &[u8]) -> io::Result<()> {
            Ok(())
        }
    }

    fn rejected_without_writing(inline: Inline) {
        let document = Document {
            blocks: vec![Block::Para(vec![inline])],
            ..Document::empty()
        };
        let mut sink = Sink::default();
        let error = IcmlWriter
            .write(
                &document,
                &FormatOptions::default(),
                &mut ConversionContext::new(folio_core::resource::ResourceOptions {
                    input_base: std::path::PathBuf::from("."),
                    allowed_roots: Vec::new(),
                    search_paths: Vec::new(),
                    quotas: Default::default(),
                    source: None,
                })
                .unwrap(),
                &mut sink,
            )
            .unwrap_err();
        assert!(error.message.contains("XML 1.0-forbidden character U+0001"));
        assert_eq!(sink.writes, 0);
    }

    #[test]
    fn rejects_forbidden_xml_character_in_text_before_writing() {
        rejected_without_writing(Inline::Str("bad\u{1}text".to_owned()));
    }

    #[test]
    fn rejects_forbidden_xml_character_in_url_attribute_before_writing() {
        rejected_without_writing(Inline::Link(
            folio_core::model::Attr::empty(),
            vec![Inline::Str("link".to_owned())],
            folio_core::model::Target {
                url: "https://example.org/\u{1}".to_owned(),
                title: String::new(),
            },
        ));
    }
}
