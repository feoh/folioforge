//! InDesign ICML fragment writer.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, Table};
use folio_core::resource::ConversionContext;
use std::collections::BTreeSet;

pub struct IcmlWriter;

impl Writer for IcmlWriter {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        let mut state = State {
            output: &mut output,
            hyperlink_id: 0,
            destination_ids: BTreeSet::new(),
        };
        for block in &document.blocks {
            state.block(block)?;
        }
        if output.is_empty() {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("icml", format!("failed writing output: {error}")))
    }
}

struct State<'a> {
    output: &'a mut String,
    hyperlink_id: usize,
    destination_ids: BTreeSet<String>,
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
                self.output.push_str("<Br />\n");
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
                    self.output.push_str("<Br />\n");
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
                self.output.push_str(&format!(
                    "  <HyperlinkTextSource Self=\"htss-{}\" Name=\"\" Hidden=\"false\">\n",
                    self.hyperlink_id
                ));
                self.character_range(&character_style, &text, destination, "    ")?;
                self.output.push_str("  </HyperlinkTextSource>\n");
                let _ = target;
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
                    .push_str(&self.destination_ids.len().to_string());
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
    fn table(&mut self, table: &Table) -> Result<(), FormatError> {
        let rows: Vec<_> = table
            .head
            .rows
            .iter()
            .map(|row| (&row.cells, true))
            .chain(
                table
                    .bodies
                    .iter()
                    .flat_map(|body| body.body_rows.iter().map(|row| (&row.cells, false))),
            )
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
        self.output.push_str("</Table>\n<ParagraphStyleRange AppliedParagraphStyle=\"ParagraphStyle/TableCaption\">\n</ParagraphStyleRange>\n");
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
    for (_, text, target) in nested {
        push(result, style, &text, target);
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
