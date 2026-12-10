//! Shared OpenDocument content mapping used by flat XML and package writers.
//!
//! Package manifests and media transport are intentionally outside this module;
//! callers provide the OpenDocument document element around this content subtree.
use folio_core::model::{Block, Document, Inline, ListNumberDelimiter, ListNumberStyle, MathType};
use std::collections::{BTreeMap, HashSet};

/// A text style's directly declared properties and optional parent style.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TextStyle {
    pub parent: Option<String>,
    pub properties: BTreeMap<String, String>,
}

/// Automatic and named OpenDocument text styles indexed by their style names.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StyleCatalog {
    styles: BTreeMap<String, TextStyle>,
}

impl StyleCatalog {
    pub fn insert(&mut self, name: impl Into<String>, style: TextStyle) {
        self.styles.insert(name.into(), style);
    }

    /// Resolve properties from the selected style followed by its parent chain.
    /// Missing styles and cyclic/missing parents safely fall back to properties
    /// available in the styles that can be resolved.
    pub fn resolve(&self, name: &str) -> BTreeMap<String, String> {
        let mut properties = BTreeMap::new();
        let mut current = Some(name);
        let mut visited = HashSet::new();
        while let Some(style_name) = current {
            if !visited.insert(style_name.to_owned()) {
                break;
            }
            let Some(style) = self.styles.get(style_name) else {
                break;
            };
            for (key, value) in &style.properties {
                properties
                    .entry(key.clone())
                    .or_insert_with(|| value.clone());
            }
            current = style.parent.as_deref();
        }
        properties
    }
}

/// Emit a deterministic `office:body/office:text` subtree.
///
/// Both flat OpenDocument XML and ODT writers should embed this exact subtree,
/// keeping content mapping independent of package layout and media transport.
pub fn emit_content(document: &Document) -> String {
    let mut emitter = Emitter::default();
    emitter.write_blocks(&document.blocks);
    format!(
        "<office:body><office:text>{}</office:text></office:body>",
        emitter.output
    )
}

#[derive(Default)]
struct Emitter {
    output: String,
}

impl Emitter {
    fn write_blocks(&mut self, blocks: &[Block]) {
        for block in blocks {
            match block {
                Block::Plain(inlines) | Block::Para(inlines) => {
                    self.output.push_str("<text:p>");
                    self.write_inlines(inlines);
                    self.output.push_str("</text:p>");
                }
                Block::Header(level, _, inlines) => {
                    self.output.push_str(&format!(
                        "<text:h text:outline-level=\"{}\">",
                        level.clamp(&1, &10)
                    ));
                    self.write_inlines(inlines);
                    self.output.push_str("</text:h>");
                }
                Block::BulletList(items) => self.write_list(items, None),
                Block::OrderedList(attributes, items) => self.write_list(items, Some(attributes)),
                Block::BlockQuote(children) => {
                    self.output.push_str("<text:section>");
                    self.write_blocks(children);
                    self.output.push_str("</text:section>");
                }
                Block::Div(_, children) | Block::Figure(_, _, children) => {
                    self.write_blocks(children)
                }
                Block::CodeBlock(_, code) => {
                    self.output.push_str("<text:p text:style-name=\"Code\">");
                    self.output.push_str(&escape_xml(code));
                    self.output.push_str("</text:p>");
                }
                Block::LineBlock(lines) => {
                    self.output.push_str("<text:p>");
                    for (index, line) in lines.iter().enumerate() {
                        if index > 0 {
                            self.output.push_str("<text:line-break/>");
                        }
                        self.write_inlines(line);
                    }
                    self.output.push_str("</text:p>");
                }
                Block::HorizontalRule => self
                    .output
                    .push_str("<text:p text:style-name=\"Horizontal_20_Rule\"/>"),
                Block::Table(table) => self.write_table(table),
                Block::DefinitionList(items) => {
                    for (term, definitions) in items {
                        self.output
                            .push_str("<text:p text:style-name=\"Definition_20_Term\">");
                        self.write_inlines(term);
                        self.output.push_str("</text:p>");
                        for definition in definitions {
                            self.write_blocks(definition);
                        }
                    }
                }
                Block::RawBlock(format, raw) if format == "opendocument" => {
                    self.output.push_str(raw)
                }
                Block::RawBlock(_, _) => {}
            }
        }
    }

    fn write_list(
        &mut self,
        items: &[Vec<Block>],
        attrs: Option<&folio_core::model::ListAttributes>,
    ) {
        self.output.push_str("<text:list");
        if let Some(attrs) = attrs {
            self.output.push_str(&format!(
                " text:style-name=\"{}\"",
                numbering_style(attrs.style, attrs.delimiter)
            ));
            if attrs.start != 1 {
                self.output.push_str(&format!(
                    " text:continue-numbering=\"false\" text:start-value=\"{}\"",
                    attrs.start
                ));
            }
        }
        self.output.push('>');
        for item in items {
            self.output.push_str("<text:list-item>");
            self.write_blocks(item);
            self.output.push_str("</text:list-item>");
        }
        self.output.push_str("</text:list>");
    }

    fn write_table(&mut self, table: &folio_core::model::Table) {
        self.output.push_str("<table:table>");
        if !table.head.rows.is_empty() {
            self.output.push_str("<table:table-header-rows>");
            self.write_rows(&table.head.rows);
            self.output.push_str("</table:table-header-rows>");
        }
        for body in &table.bodies {
            self.write_rows(&body.intermediate_head);
            self.write_rows(&body.body_rows);
        }
        self.write_rows(&table.foot.rows);
        self.output.push_str("</table:table>");
    }

    fn write_rows(&mut self, rows: &[folio_core::model::Row]) {
        for row in rows {
            self.output.push_str("<table:table-row>");
            for cell in &row.cells {
                self.output.push_str("<table:table-cell");
                if cell.column_span > 1 {
                    self.output.push_str(&format!(
                        " table:number-columns-spanned=\"{}\"",
                        cell.column_span
                    ));
                }
                if cell.row_span > 1 {
                    self.output
                        .push_str(&format!(" table:number-rows-spanned=\"{}\"", cell.row_span));
                }
                self.output.push('>');
                self.write_blocks(&cell.blocks);
                self.output.push_str("</table:table-cell>");
            }
            self.output.push_str("</table:table-row>");
        }
    }

    fn write_inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            match inline {
                Inline::Str(value) => self.output.push_str(&escape_xml(value)),
                Inline::Space => self.output.push(' '),
                Inline::SoftBreak => self.output.push(' '),
                Inline::LineBreak => self.output.push_str("<text:line-break/>"),
                Inline::Emph(children)
                | Inline::Strong(children)
                | Inline::Underline(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children) => {
                    let name = match inline {
                        Inline::Emph(_) => "Emphasis",
                        Inline::Strong(_) => "Strong",
                        Inline::Underline(_) => "Underline",
                        Inline::Strikeout(_) => "Strikeout",
                        Inline::Superscript(_) => "Superscript",
                        Inline::Subscript(_) => "Subscript",
                        _ => "SmallCaps",
                    };
                    self.output.push_str("<text:span text:style-name=\"");
                    self.output.push_str(name);
                    self.output.push_str("\">");
                    self.write_inlines(children);
                    self.output.push_str("</text:span>");
                }
                Inline::Span(attr, children) => {
                    let style = attr.classes.first().cloned().or_else(|| {
                        attr.key_values
                            .iter()
                            .find(|(key, _)| key == "style-name")
                            .map(|(_, value)| value.clone())
                    });
                    if let Some(style) = style {
                        self.output.push_str("<text:span text:style-name=\"");
                        self.output.push_str(&escape_xml(&style));
                        self.output.push_str("\">");
                        self.write_inlines(children);
                        self.output.push_str("</text:span>");
                    } else {
                        self.write_inlines(children);
                    }
                }
                Inline::Code(_, text) => {
                    self.output.push_str("<text:span text:style-name=\"Code\">");
                    self.output.push_str(&escape_xml(text));
                    self.output.push_str("</text:span>");
                }
                Inline::Link(_, children, target) => {
                    self.output.push_str("<text:a xlink:href=\"");
                    self.output.push_str(&escape_xml(&target.url));
                    self.output.push_str("\">");
                    self.write_inlines(children);
                    self.output.push_str("</text:a>");
                }
                Inline::Image(_, alt, target) => {
                    self.output
                        .push_str("<draw:frame><draw:image xlink:href=\"");
                    self.output.push_str(&escape_xml(&target.url));
                    self.output.push_str("\"/></draw:frame>");
                    if !alt.is_empty() {
                        self.write_inlines(alt);
                    }
                }
                Inline::Note(blocks) => {
                    self.output
                        .push_str("<text:note text:note-class=\"footnote\"><text:note-body>");
                    self.write_blocks(blocks);
                    self.output.push_str("</text:note-body></text:note>");
                }
                Inline::Quoted(_, children) | Inline::Cite(_, children) => {
                    self.write_inlines(children)
                }
                Inline::Math(kind, tex) => {
                    self.output.push_str(if *kind == MathType::DisplayMath {
                        "<text:p>"
                    } else {
                        "<text:span>"
                    });
                    self.output.push_str(&escape_xml(tex));
                    self.output.push_str(if *kind == MathType::DisplayMath {
                        "</text:p>"
                    } else {
                        "</text:span>"
                    });
                }
                Inline::RawInline(format, text) if format == "opendocument" => {
                    self.output.push_str(text)
                }
                Inline::RawInline(_, _) => {}
            }
        }
    }
}

fn numbering_style(style: ListNumberStyle, delimiter: ListNumberDelimiter) -> &'static str {
    match (style, delimiter) {
        (ListNumberStyle::LowerAlpha, ListNumberDelimiter::OneParen) => "LowerAlphaParen",
        (ListNumberStyle::UpperAlpha, ListNumberDelimiter::OneParen) => "UpperAlphaParen",
        (ListNumberStyle::LowerRoman, ListNumberDelimiter::OneParen) => "LowerRomanParen",
        (ListNumberStyle::UpperRoman, ListNumberDelimiter::OneParen) => "UpperRomanParen",
        (ListNumberStyle::LowerAlpha, _) => "LowerAlpha",
        (ListNumberStyle::UpperAlpha, _) => "UpperAlpha",
        (ListNumberStyle::LowerRoman, _) => "LowerRoman",
        (ListNumberStyle::UpperRoman, _) => "UpperRoman",
        (
            ListNumberStyle::DefaultStyle | ListNumberStyle::Example | ListNumberStyle::Decimal,
            _,
        ) => "Numbering",
    }
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::model::{
        Attr, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
    };

    #[test]
    fn automatic_styles_inherit_without_collapsing_distinct_style_names() {
        let mut styles = StyleCatalog::default();
        styles.insert(
            "Base",
            TextStyle {
                parent: None,
                properties: BTreeMap::from([
                    ("font-weight".into(), "normal".into()),
                    ("font-style".into(), "normal".into()),
                ]),
            },
        );
        styles.insert(
            "AutoBold",
            TextStyle {
                parent: Some("Base".into()),
                properties: BTreeMap::from([("font-weight".into(), "bold".into())]),
            },
        );
        styles.insert(
            "AutoItalic",
            TextStyle {
                parent: Some("Base".into()),
                properties: BTreeMap::from([("font-style".into(), "italic".into())]),
            },
        );
        assert_eq!(
            styles
                .resolve("AutoBold")
                .get("font-weight")
                .map(String::as_str),
            Some("bold")
        );
        assert_eq!(
            styles
                .resolve("AutoItalic")
                .get("font-style")
                .map(String::as_str),
            Some("italic")
        );
        assert_eq!(styles.resolve("absent"), BTreeMap::new());
    }

    #[test]
    fn content_emitter_maps_paragraph_inline_notes_lists_tables_and_images() {
        let mut document = Document::empty();
        document.blocks = vec![
            Block::Para(vec![
                Inline::Str("A & B".into()),
                Inline::Strong(vec![Inline::Str("bold".into())]),
                Inline::Note(vec![Block::Para(vec![Inline::Str("note".into())])]),
                Inline::Image(
                    Attr::empty(),
                    vec![],
                    folio_core::model::Target {
                        url: "Pictures/a.png".into(),
                        title: String::new(),
                    },
                ),
            ]),
            Block::OrderedList(
                ListAttributes {
                    start: 3,
                    style: ListNumberStyle::LowerAlpha,
                    delimiter: ListNumberDelimiter::OneParen,
                },
                vec![vec![Block::Para(vec![Inline::Str("item".into())])]],
            ),
        ];
        let content = emit_content(&document);
        assert!(
            content.contains(
                "<text:p>A &amp; B<text:span text:style-name=\"Strong\">bold</text:span>"
            )
        );
        assert!(content.contains("<text:note text:note-class=\"footnote\">"));
        assert!(content.contains("text:start-value=\"3\""));
        assert!(content.contains("<draw:image xlink:href=\"Pictures/a.png\""));
    }
}
