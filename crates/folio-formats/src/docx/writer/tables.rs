//! Tables and figures.
use super::{BlockFormat, DocumentWriter, RunFormat, inlines::stringify, package::StyleKind};
use crate::docx::{reader::inlines::for_each_inline_list, xml::escape};
use crate::registry::CaptionPosition;
use folio_core::model::{Alignment, Attr, Block, Caption, Inline, Row, Table};

/// Text width that relative column widths are shares of, in twentieths of a point.
const TEXT_WIDTH: f64 = 7920.0;

fn justification(alignment: Alignment) -> Option<&'static str> {
    match alignment {
        Alignment::Default => None,
        Alignment::Left => Some("left"),
        Alignment::Right => Some("right"),
        Alignment::Center => Some("center"),
    }
}

/// A grid position covered by a cell further up.
#[derive(Clone, Copy, Default)]
struct Covered {
    rows: i64,
    /// Width of the covering cell, kept at its first column.
    span: i64,
}

/// Where a row stands in its table section.
struct RowPlace {
    is_head: bool,
    /// Rows of the section from this one on.
    remaining_rows: usize,
}

impl DocumentWriter<'_> {
    pub(super) fn table(
        &mut self,
        table: &Table,
        format: &BlockFormat,
        run: &RunFormat,
        output: &mut Vec<String>,
    ) {
        let below = self.options.markup.table_caption_position == Some(CaptionPosition::Below);
        if !below {
            self.table_caption(table, format, run, output);
        }
        let has_any_widths = table.columns.iter().any(|column| column.width.is_some());
        let has_widths = table.columns.is_empty()
            || table
                .columns
                .iter()
                .all(|column| column.width.is_some_and(|width| width != 0.0));
        let layout = if has_any_widths {
            "<w:tblLayout w:type=\"fixed\" />"
        } else {
            ""
        };
        let share = 1.0 / table.columns.len().max(1) as f64;
        let widths = table
            .columns
            .iter()
            .map(|column| {
                let width = if has_widths {
                    column.width.unwrap_or(0.0)
                } else {
                    share
                };
                (width * TEXT_WIDTH) as i64
            })
            .collect::<Vec<_>>();
        let total = table
            .columns
            .iter()
            .filter_map(|column| column.width)
            .sum::<f64>();
        let has_columns = !table.columns.is_empty();
        let has_head = !table.head.rows.is_empty();
        let head = i32::from(has_head);
        let place = format.list.map_or_else(String::new, |place| {
            format!(
                "<w:jc w:val=\"left\" /><w:tblInd w:w=\"{}\" w:type=\"dxa\" />",
                720 * (place.level + 1)
            )
        });
        let foot = i32::from(!table.foot.rows.is_empty());
        let (width, layout) = if has_widths {
            (
                format!(
                    "<w:tblW w:type=\"pct\" w:w=\"{}\" />",
                    (total * 5000.0).round_ties_even() as i64
                ),
                layout,
            )
        } else {
            ("<w:tblW w:type=\"auto\" w:w=\"0\" />".to_owned(), layout)
        };
        let caption = stringify_blocks(&table.caption.long);
        let caption = if caption.is_empty() {
            String::new()
        } else {
            format!("<w:tblCaption w:val=\"{}\" />", escape(&caption))
        };
        let grid = widths
            .iter()
            .map(|width| format!("<w:gridCol w:w=\"{width}\" />"))
            .collect::<String>();
        let style = super::attribute(&table.attr, "custom-style").unwrap_or("Table");
        let style = self.reference.styles.id(StyleKind::Table, style);
        let mut xml = format!(
            "<w:tbl><w:tblPr><w:tblStyle w:val=\"{}\" />{width}{place}{layout}<w:tblLook w:firstRow=\"{head}\" w:lastRow=\"{foot}\" w:firstColumn=\"0\" w:lastColumn=\"0\" w:noHBand=\"0\" w:noVBand=\"0\" w:val=\"00{}\" />{caption}</w:tblPr><w:tblGrid>{grid}</w:tblGrid>",
            escape(&style),
            if has_head { "20" } else { "00" },
        );
        let alignments = table
            .columns
            .iter()
            .map(|column| column.alignment)
            .collect::<Vec<_>>();
        let cell_format = BlockFormat {
            list: None,
            in_table: true,
            ..format.clone()
        };
        self.left_table = false;
        let mut section = |writer: &mut Self, rows: &[Row], is_head: bool| {
            let mut covered = vec![Covered::default(); alignments.len()];
            for (index, row) in rows.iter().enumerate() {
                xml.push_str(&writer.table_row(
                    row,
                    &RowPlace {
                        is_head,
                        remaining_rows: rows.len() - index,
                    },
                    &alignments,
                    &mut covered,
                    &cell_format,
                    run,
                ));
            }
        };
        // Without columns, Pandoc emits no table rows because no cells can be rendered.
        if has_columns {
            section(self, &table.head.rows, true);
            for body in &table.bodies {
                section(self, &body.intermediate_head, false);
                section(self, &body.body_rows, false);
            }
            section(self, &table.foot.rows, false);
        }
        self.left_table = true;
        xml.push_str("</w:tbl>");
        output.push(xml);
        if below {
            self.table_caption(table, format, run, output);
        }
    }

    fn table_row(
        &mut self,
        row: &Row,
        place: &RowPlace,
        alignments: &[Alignment],
        covered: &mut [Covered],
        format: &BlockFormat,
        run: &RunFormat,
    ) -> String {
        let mut xml = "<w:tr>".to_owned();
        if place.is_head {
            xml.push_str("<w:trPr><w:tblHeader w:val=\"on\" /></w:trPr>");
        }
        let mut cells = row.cells.iter();
        let mut column = 0;
        while column < covered.len() {
            if covered[column].rows > 0 {
                let span = covered[column].span.max(1);
                xml.push_str(&format!("<w:tc><w:tcPr><w:gridSpan w:val=\"{span}\" />"));
                xml.push_str("<w:vMerge w:val=\"continue\" /></w:tcPr><w:p><w:pPr /></w:p></w:tc>");
                let end = (column + span as usize).min(covered.len());
                for position in &mut covered[column..end] {
                    position.rows -= 1;
                }
                column = end;
                continue;
            }
            let Some(cell) = cells.next() else {
                let style = escape(&self.paragraph_style("Compact"));
                xml.push_str(&format!(
                    "<w:tc><w:tcPr /><w:p><w:pPr><w:pStyle w:val=\"{style}\" /></w:pPr></w:p></w:tc>"
                ));
                column += 1;
                continue;
            };
            let end = (column + cell.column_span.max(1) as usize).min(covered.len());
            let span = (end - column) as i64;
            // Pandoc does not merge cells beyond the current table section.
            let row_span = cell.row_span.max(1).min(place.remaining_rows as i64);
            let mut properties = String::new();
            if span > 1 {
                properties.push_str(&format!("<w:gridSpan w:val=\"{span}\" />"));
            }
            if row_span > 1 {
                properties.push_str("<w:vMerge w:val=\"restart\" />");
            }
            let alignment = match cell.alignment {
                Alignment::Default => alignments[column],
                other => other,
            };
            let format = BlockFormat {
                alignment: justification(alignment).or(format.alignment),
                ..format.clone()
            };
            self.first_paragraph = true;
            let mut content = if cell.blocks.is_empty() {
                vec![format!(
                    "<w:p><w:pPr><w:pStyle w:val=\"{}\" /></w:pPr></w:p>",
                    escape(&self.paragraph_style("Compact"))
                )]
            } else {
                self.blocks(&cell.blocks, &format, run)
            };
            end_with_paragraph(&mut content);
            let properties = if properties.is_empty() {
                "<w:tcPr />".to_owned()
            } else {
                format!("<w:tcPr>{properties}</w:tcPr>")
            };
            xml.push_str(&format!("<w:tc>{properties}{}</w:tc>", content.concat()));
            for (index, position) in covered[column..end].iter_mut().enumerate() {
                *position = Covered {
                    rows: row_span - 1,
                    span: if index == 0 { span } else { 0 },
                };
            }
            column = end;
        }
        xml.push_str("</w:tr>");
        xml
    }

    fn table_caption(
        &mut self,
        table: &Table,
        format: &BlockFormat,
        run: &RunFormat,
        output: &mut Vec<String>,
    ) {
        if table.caption.long.is_empty() {
            return;
        }
        // Plain text in a list is compact, also as a caption.
        let is_plain = matches!(table.caption.long.as_slice(), [Block::Plain(_)]);
        let style = if format.list.is_some() && is_plain {
            "Compact"
        } else {
            "Table Caption"
        };
        let caption = BlockFormat {
            style: Some(self.paragraph_style(style)),
            list: None,
            in_table: format.in_table || format.list.is_some(),
            ..format.clone()
        };
        let mut blocks = table.caption.long.clone();
        if self.native_numbering {
            self.captioned_tables += 1;
            let number = self.captioned_tables;
            let bookmark = match table.attr.identifier.as_str() {
                "" => format!("table{number}"),
                identifier => identifier.to_owned(),
            };
            self.number_caption(
                &mut blocks,
                self.caption_labels.1,
                "Table",
                number,
                &bookmark,
            );
        }
        output.append(&mut self.blocks(&blocks, &caption, run));
    }

    /// Put a label with a number that Word keeps up to date before a caption.
    fn number_caption(
        &mut self,
        caption: &mut [Block],
        label: &str,
        sequence: &str,
        number: usize,
        bookmark: &str,
    ) {
        let Some(Block::Plain(inlines) | Block::Para(inlines)) = caption.first_mut() else {
            return;
        };
        let raw = |xml: String| Inline::RawInline("openxml".into(), xml);
        let id = self.unique_id();
        let name = escape(&super::bookmark_name(bookmark));
        inlines.splice(
            0..0,
            [
                raw(format!("<w:bookmarkStart w:id=\"{id}\" w:name=\"{name}\" />")),
                Inline::Str(format!("{label}\u{a0}")),
                raw(format!(
                    "<w:fldSimple w:instr=\"SEQ {sequence} \\* ARABIC \"><w:r><w:t>{number}</w:t></w:r></w:fldSimple><w:bookmarkEnd w:id=\"{id}\" />"
                )),
                Inline::Str(": ".into()),
            ],
        );
    }

    fn figure_caption(
        &mut self,
        attr: &Attr,
        caption: &Caption,
        format: &BlockFormat,
        run: &RunFormat,
        output: &mut Vec<String>,
    ) {
        if caption.long.is_empty() {
            return;
        }
        let caption_format = BlockFormat {
            style: Some(self.paragraph_style("Image Caption")),
            ..format.clone()
        };
        let mut caption = caption
            .long
            .iter()
            .map(|block| match block {
                Block::Plain(content) => Block::Para(content.clone()),
                other => other.clone(),
            })
            .collect::<Vec<_>>();
        if self.native_numbering {
            self.captioned_figures += 1;
            let number = self.captioned_figures;
            let bookmark = match attr.identifier.as_str() {
                "" => format!("ref_fig{number}"),
                identifier => format!("ref_{identifier}"),
            };
            self.number_caption(
                &mut caption,
                self.caption_labels.0,
                "Figure",
                number,
                &bookmark,
            );
        }
        output.append(&mut self.blocks(&caption, &caption_format, run));
    }

    pub(super) fn figure(
        &mut self,
        attr: &Attr,
        caption: &Caption,
        content: &[Block],
        format: &BlockFormat,
        run: &RunFormat,
        output: &mut Vec<String>,
    ) {
        let above = self.options.markup.figure_caption_position == Some(CaptionPosition::Above);
        if above {
            self.figure_caption(attr, caption, format, run, output);
        }
        let image = match content {
            [Block::Plain(inlines) | Block::Para(inlines)] => match inlines.as_slice() {
                [Inline::Image(_, _, target)] if self.picture(&target.url).is_some() => {
                    Some(inlines)
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(image) = image {
            let style = if caption.long.is_empty() {
                "Figure"
            } else {
                "Captioned Figure"
            };
            let style = self.paragraph_style(style);
            output.push(self.paragraph(image, Some(&style), format, run));
        } else {
            self.item_starts = false;
            self.left_table = false;
            let cell_format = BlockFormat {
                in_table: true,
                alignment: Some("center"),
                ..format.clone()
            };
            let mut cells = String::new();
            let mut content = content.to_vec();
            let columns = content.len();
            for_each_inline_list(&mut content, &mut |inlines| {
                for inline in inlines {
                    if let Inline::Image(attr, ..) = inline {
                        share_width(attr, columns);
                    }
                }
            });
            for block in &content {
                self.first_paragraph = true;
                let mut cell = self.blocks(std::slice::from_ref(block), &cell_format, run);
                end_with_paragraph(&mut cell);
                cells.push_str(&format!("<w:tc><w:tcPr />{}</w:tc>", cell.concat()));
            }
            self.left_table = true;
            let columns = content
                .iter()
                .map(|_| {
                    let width = TEXT_WIDTH as usize / content.len();
                    format!("<w:gridCol w:w=\"{width}\" />")
                })
                .collect::<String>();
            let row = if cells.is_empty() {
                String::new()
            } else {
                format!("<w:tr>{cells}</w:tr>")
            };
            output.push(format!(
                "<w:tbl><w:tblPr><w:tblStyle w:val=\"FigureTable\" /><w:tblW w:type=\"auto\" w:w=\"0\" /><w:jc w:val=\"center\" /><w:tblLook w:firstRow=\"0\" w:lastRow=\"0\" w:firstColumn=\"0\" w:lastColumn=\"0\" /></w:tblPr><w:tblGrid>{columns}</w:tblGrid>{row}</w:tbl>"
            ));
        }
        if !above {
            self.figure_caption(attr, caption, format, run, output);
        }
    }
}

/// Word needs a paragraph at the end of every cell.
fn end_with_paragraph(cell: &mut Vec<String>) {
    let last = cell
        .iter()
        .rev()
        .find(|element| !element.starts_with("<w:bookmarkEnd"));
    if last.is_none_or(|last| last.starts_with("<w:tbl>")) {
        cell.push("<w:p />".to_owned());
    }
}

/// Shrink an image to its share of a figure that sets several side by side.
fn share_width(attr: &mut Attr, columns: usize) {
    let mut has_width = false;
    for (key, value) in &mut attr.key_values {
        if (key == "width" || key == "height")
            && let Some(shared) = divided_length(value, columns)
        {
            has_width |= key == "width";
            *value = shared;
        }
    }
    if !has_width {
        attr.key_values.retain(|(key, _)| key != "width");
        let share = shortened(100.0 / columns as f64);
        attr.key_values
            .push(("width".to_owned(), format!("{share}%")));
    }
}

/// Five decimals, cut off rather than rounded.
fn shortened(value: f64) -> f64 {
    (value * 100_000.0).trunc() / 100_000.0
}

fn divided_length(value: &str, divisor: usize) -> Option<String> {
    let end = value
        .find(|character: char| !(character.is_ascii_digit() || character == '.'))
        .unwrap_or(value.len());
    let number = value[..end].parse::<f64>().ok()?;
    let shared = number / divisor as f64;
    match value[end..].trim() {
        "" | "px" => Some(format!("{}px", shared.round_ties_even())),
        unit @ ("%" | "in" | "inch" | "cm" | "mm" | "pt" | "pc" | "em") => {
            Some(format!("{}{unit}", shortened(shared)))
        }
        _ => None,
    }
}

/// The text in blocks without any code.
pub(crate) fn stringify_blocks(blocks: &[Block]) -> String {
    fn collect(blocks: &[Block], output: &mut String) {
        for block in blocks {
            match block {
                Block::Plain(content) | Block::Para(content) | Block::Header(_, _, content) => {
                    output.push_str(&stringify(content));
                }
                Block::LineBlock(lines) => {
                    for line in lines {
                        output.push_str(&stringify(line));
                    }
                }
                Block::BlockQuote(children) | Block::Div(_, children) => collect(children, output),
                Block::Figure(_, caption, children) => {
                    collect(&caption.long, output);
                    collect(children, output);
                }
                Block::BulletList(items) | Block::OrderedList(_, items) => {
                    for item in items {
                        collect(item, output);
                    }
                }
                Block::DefinitionList(entries) => {
                    for (term, definitions) in entries {
                        output.push_str(&stringify(term));
                        for definition in definitions {
                            collect(definition, output);
                        }
                    }
                }
                Block::Table(table) => {
                    collect(&table.caption.long, output);
                    let bodies = table
                        .bodies
                        .iter()
                        .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows));
                    for row in table.head.rows.iter().chain(bodies).chain(&table.foot.rows) {
                        for cell in &row.cells {
                            collect(&cell.blocks, output);
                        }
                    }
                }
                Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
            }
        }
    }
    let mut output = String::new();
    collect(blocks, &mut output);
    output
}
