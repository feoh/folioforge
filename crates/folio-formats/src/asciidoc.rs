//! Deliberately narrow AsciiDoc writers for independently verified safe syntax.
//!
//! These adapters are not registered: they reject document constructs and text
//! outside the checked subset rather than silently emitting lossy output.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Alignment, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
    MathType, MetaValue, QuoteType, Table,
};
use folio_core::resource::ConversionContext;

#[derive(Clone, Copy, Debug, Default)]
pub struct AsciiDocWriter;

#[derive(Clone, Copy, Debug, Default)]
pub struct AsciiDocLegacyWriter;

#[derive(Clone, Copy, Debug, Default)]
pub struct AsciidoctorWriter;

#[derive(Clone, Copy)]
enum Dialect {
    Modern,
    Legacy,
}

impl Writer for AsciiDocWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_document("asciidoc", Dialect::Modern, document, options, sink)
    }
}

impl Writer for AsciiDocLegacyWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_document("asciidoc_legacy", Dialect::Legacy, document, options, sink)
    }
}

impl Writer for AsciidoctorWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        write_document("asciidoctor", Dialect::Modern, document, options, sink)
    }
}

fn write_document(
    format: &str,
    dialect: Dialect,
    document: &Document,
    options: &FormatOptions,
    sink: &mut dyn ArtifactSink,
) -> Result<(), FormatError> {
    let auto_identifiers = validate_writer_extensions(format, dialect, options)?;
    if options.template != crate::template::TemplateOptions::default() {
        return Err(unsupported(
            format,
            "custom templates, template variables, and includes are unsupported",
        ));
    }
    let mut output = String::new();
    if options.standalone {
        write_standalone_metadata(format, dialect, document, &mut output)?;
        if !output.is_empty() {
            output.push_str("\n\n");
        }
    }
    let mut has_block = false;
    let mut previous_was_raw = false;
    for block in &document.blocks {
        if matches!(block, Block::RawBlock(raw_format, _) if raw_format != "asciidoc") {
            continue;
        }
        if has_block && !previous_was_raw {
            output.push_str("\n\n");
        }
        match block {
            Block::Plain(inlines) => write_paragraph_inlines(
                format,
                dialect,
                inlines,
                options.wrap,
                options.columns,
                &mut output,
            )?,
            Block::Para(inlines) => match inlines.as_slice() {
                [Inline::Math(MathType::DisplayMath, math)] => {
                    write_display_math(format, dialect, math, &mut output)?
                }
                _ => write_paragraph_inlines(
                    format,
                    dialect,
                    inlines,
                    options.wrap,
                    options.columns,
                    &mut output,
                )?,
            },
            Block::LineBlock(lines) => write_line_block(format, dialect, lines, &mut output)?,
            Block::RawBlock(raw_format, content) if raw_format == "asciidoc" => {
                output.push_str(content)
            }
            Block::RawBlock(_, _) => unreachable!("non-Asciidoc raw blocks were skipped above"),
            Block::CodeBlock(attr, code) => write_code_block(format, attr, code, &mut output)?,
            Block::HorizontalRule => output.push_str("'''''"),
            Block::Table(table) => write_table(format, table, &mut output)?,
            Block::Figure(attr, caption, content) => {
                write_figure(format, dialect, attr, caption, content, &mut output)?
            }
            Block::BlockQuote(children) => write_block_quote(
                format,
                dialect,
                children,
                options.wrap,
                options.columns,
                &mut output,
            )?,
            Block::Div(attr, children) => write_admonition_div(
                format,
                dialect,
                attr,
                children,
                options.wrap,
                options.columns,
                &mut output,
            )?,
            Block::DefinitionList(items) => {
                write_definition_list(format, dialect, items, &mut output)?
            }
            Block::BulletList(items) => {
                write_list(format, dialect, items, None, 1, 1, &mut output)?
            }
            Block::OrderedList(attributes, items) => {
                write_list(format, dialect, items, Some(*attributes), 1, 1, &mut output)?
            }
            Block::Header(level, attr, inlines)
                if (1..=6).contains(level)
                    && attr.classes.is_empty()
                    && attr.key_values.is_empty()
                    && (attr.identifier.is_empty() || safe_identifier(&attr.identifier)) =>
            {
                if !attr.identifier.is_empty()
                    && (!auto_identifiers
                        || generated_heading_identifier(inlines).as_deref()
                            != Some(attr.identifier.as_str()))
                {
                    output.push_str("[[");
                    output.push_str(&attr.identifier);
                    output.push_str("]]\n");
                }
                output.push_str(&"=".repeat(*level as usize + 1));
                output.push(' ');
                write_inlines(format, dialect, inlines, &mut output)?;
            }
            _ => {
                return Err(unsupported(
                    format,
                    "only plain paragraphs and un-attributed level 1-6 headings are supported",
                ));
            }
        }
        previous_was_raw =
            matches!(block, Block::RawBlock(raw_format, _) if raw_format == "asciidoc");
        has_block = true;
    }
    if !options.standalone || has_block {
        output.push('\n');
    }
    sink.write_main(output.as_bytes())
        .map_err(|error| FormatError::new(format, format!("failed writing output: {error}")))
}

fn write_figure(
    format: &str,
    dialect: Dialect,
    attr: &folio_core::model::Attr,
    caption: &folio_core::model::Caption,
    content: &[Block],
    output: &mut String,
) -> Result<(), FormatError> {
    if !attr_is_empty(attr) || caption.short.is_some() {
        return Err(unsupported(
            format,
            "figure attributes and short captions are unsupported",
        ));
    }
    let image = match content {
        [Block::Plain(inlines)] | [Block::Para(inlines)] => match inlines.as_slice() {
            [Inline::Image(image_attr, _alt, target)]
                if attr_is_empty(image_attr)
                    && target.title.is_empty()
                    && safe_image_target(&target.url) =>
            {
                target
            }
            _ => return Err(unsupported(format, "figures must contain one safe image")),
        },
        _ => return Err(unsupported(format, "figures must contain one safe image")),
    };
    let caption_blocks = match caption.long.as_slice() {
        [] => Vec::new(),
        [Block::Plain(inlines)] | [Block::Para(inlines)] => {
            let mut rendered = String::new();
            write_inlines(format, dialect, inlines, &mut rendered)?;
            if rendered.is_empty() || rendered.contains('\n') || rendered.contains(']') {
                return Err(unsupported(
                    format,
                    "figure captions must be nonempty single-line text",
                ));
            }
            vec![rendered]
        }
        _ => {
            return Err(unsupported(
                format,
                "figure captions must be one plain paragraph",
            ));
        }
    };
    if let Some(caption) = caption_blocks.first() {
        output.push('.');
        output.push_str(caption);
        output.push('\n');
    }
    output.push_str("image::");
    output.push_str(&image.url);
    output.push('[');
    if let Some(caption) = caption_blocks.first() {
        output.push_str(caption);
    }
    output.push(']');
    Ok(())
}

fn write_line_block(
    format: &str,
    dialect: Dialect,
    lines: &[Vec<Inline>],
    output: &mut String,
) -> Result<(), FormatError> {
    output.push_str("[verse]\n--\n");
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            output.push('\n');
        }
        write_inlines(format, dialect, line, output)?;
    }
    output.push_str("\n--");
    Ok(())
}

fn write_paragraph_inlines(
    format: &str,
    dialect: Dialect,
    inlines: &[Inline],
    wrap: crate::writer::WrapMode,
    columns: usize,
    output: &mut String,
) -> Result<(), FormatError> {
    let mut line_width = 0usize;
    let mut token_start = 0usize;
    for separator in 0..=inlines.len() {
        if separator < inlines.len()
            && !matches!(inlines[separator], Inline::Space | Inline::SoftBreak)
        {
            continue;
        }
        if token_start < separator {
            let mut token = String::new();
            write_inlines(
                format,
                dialect,
                &inlines[token_start..separator],
                &mut token,
            )?;
            let token_width = token.chars().count();
            if line_width > 0 {
                let preserve_break = wrap == crate::writer::WrapMode::Preserve
                    && token_start > 0
                    && matches!(inlines[token_start - 1], Inline::SoftBreak);
                let auto_break = wrap == crate::writer::WrapMode::Auto
                    && columns > 0
                    && line_width + 1 + token_width > columns;
                if preserve_break || auto_break {
                    output.push('\n');
                    line_width = 0;
                } else {
                    output.push(' ');
                    line_width += 1;
                }
            }
            output.push_str(&token);
            line_width += token_width;
        }
        token_start = separator.saturating_add(1);
    }
    Ok(())
}

fn write_standalone_metadata(
    format: &str,
    dialect: Dialect,
    document: &Document,
    output: &mut String,
) -> Result<(), FormatError> {
    let mut lines = Vec::new();
    if let Some(title) = document.metadata.get("title") {
        let mut rendered = String::from("= ");
        write_metadata_value(format, dialect, title, &mut rendered)?;
        lines.push(rendered);
    }
    if let Some(author) = document.metadata.get("author") {
        let authors = match author {
            MetaValue::List(values) => values.as_slice(),
            value => std::slice::from_ref(value),
        };
        let mut rendered_authors = Vec::new();
        for author in authors {
            let mut rendered = String::new();
            write_metadata_value(format, dialect, author, &mut rendered)?;
            rendered_authors.push(rendered);
        }
        if !rendered_authors.is_empty() {
            lines.push(rendered_authors.join("; "));
        }
    }
    if let Some(date) = document.metadata.get("date") {
        let mut rendered = String::new();
        write_metadata_value(format, dialect, date, &mut rendered)?;
        lines.push(rendered);
    }
    output.push_str(&lines.join("\n"));
    Ok(())
}

fn write_metadata_value(
    format: &str,
    dialect: Dialect,
    value: &MetaValue,
    output: &mut String,
) -> Result<(), FormatError> {
    match value {
        MetaValue::String(text) => write_safe_text(format, text, output),
        MetaValue::Inlines(inlines) => write_inlines(format, dialect, inlines, output),
        _ => Err(unsupported(
            format,
            "standalone title, author, and date metadata must be strings or inline content",
        )),
    }
}

fn validate_writer_extensions(
    format: &str,
    dialect: Dialect,
    options: &FormatOptions,
) -> Result<bool, FormatError> {
    let supported: &[&str] = match format {
        "asciidoc" => &[
            "ascii_identifiers",
            "auto_identifiers",
            "east_asian_line_breaks",
            "gfm_auto_identifiers",
        ],
        "asciidoc_legacy" | "asciidoctor" => &["east_asian_line_breaks"],
        _ => unreachable!("AsciiDoc writer uses a fixed format name"),
    };
    for extension in &options.extensions {
        if !supported.contains(&extension.name.as_str()) {
            return Err(unsupported(
                format,
                &format!("extension {:?} is not supported", extension.name),
            ));
        }
    }
    let auto_identifiers = match dialect {
        Dialect::Modern => options
            .extensions
            .iter()
            .find(|extension| extension.name == "auto_identifiers")
            .is_none_or(|extension| extension.enabled),
        Dialect::Legacy => true,
    };
    Ok(auto_identifiers)
}

fn generated_heading_identifier(inlines: &[Inline]) -> Option<String> {
    let [Inline::Str(text)] = inlines else {
        return None;
    };
    let mut identifier = String::new();
    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            identifier.push(character.to_ascii_lowercase());
        } else if character.is_whitespace() && !identifier.is_empty() && !identifier.ends_with('-')
        {
            identifier.push('-');
        }
    }
    while identifier.ends_with('-') {
        identifier.pop();
    }
    Some(identifier)
}

fn write_block_quote(
    format: &str,
    dialect: Dialect,
    blocks: &[Block],
    wrap: crate::writer::WrapMode,
    columns: usize,
    output: &mut String,
) -> Result<(), FormatError> {
    if blocks.is_empty()
        || blocks
            .iter()
            .any(|block| !matches!(block, Block::Plain(_) | Block::Para(_)))
    {
        return Err(unsupported(
            format,
            "block quotes must contain one or more plain paragraphs",
        ));
    }
    output.push_str("____\n");
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            output.push_str("\n\n");
        }
        let (Block::Plain(inlines) | Block::Para(inlines)) = block else {
            unreachable!("block quote paragraph shape checked above")
        };
        write_paragraph_inlines(format, dialect, inlines, wrap, columns, output)?;
    }
    output.push_str("\n____");
    Ok(())
}

fn write_admonition_div(
    format: &str,
    dialect: Dialect,
    attr: &folio_core::model::Attr,
    blocks: &[Block],
    wrap: crate::writer::WrapMode,
    columns: usize,
    output: &mut String,
) -> Result<(), FormatError> {
    let admonition = match attr.classes.as_slice() {
        [class] if class == "note" => "NOTE",
        [class] if class == "tip" => "TIP",
        [class] if class == "important" => "IMPORTANT",
        [class] if class == "warning" => "WARNING",
        [class] if class == "caution" => "CAUTION",
        _ => {
            return Err(unsupported(
                format,
                "only note, tip, important, warning, or caution divs without an ID or key/value attributes are supported",
            ));
        }
    };
    if !attr.identifier.is_empty() || !attr.key_values.is_empty() {
        return Err(unsupported(
            format,
            "admonition divs cannot have an ID or key/value attributes",
        ));
    }
    let [Block::Plain(inlines) | Block::Para(inlines)] = blocks else {
        return Err(unsupported(
            format,
            "admonition divs must contain one plain paragraph",
        ));
    };
    if inlines.is_empty() {
        return Err(unsupported(
            format,
            "admonition div paragraphs must be nonempty",
        ));
    }
    output.push('[');
    output.push_str(admonition);
    output.push_str("]\n====\n");
    write_paragraph_inlines(format, dialect, inlines, wrap, columns, output)?;
    output.push_str("\n====");
    Ok(())
}

fn write_definition_list(
    format: &str,
    dialect: Dialect,
    items: &[(Vec<Inline>, Vec<Vec<Block>>)],
    output: &mut String,
) -> Result<(), FormatError> {
    if items.is_empty() {
        return Err(unsupported(
            format,
            "empty definition lists are unsupported",
        ));
    }
    for (item_index, (term, definitions)) in items.iter().enumerate() {
        if item_index > 0 {
            output.push('\n');
        }
        if term.is_empty() || definitions.is_empty() {
            return Err(unsupported(
                format,
                "definition-list terms and definitions must be nonempty",
            ));
        }
        write_inlines(format, dialect, term, output)?;
        output.push_str("::\n  ");
        for (index, definition) in definitions.iter().enumerate() {
            let [Block::Plain(inlines) | Block::Para(inlines)] = definition.as_slice() else {
                return Err(unsupported(
                    format,
                    "definitions must contain exactly one plain paragraph",
                ));
            };
            if index > 0 {
                output.push_str("\n  +\n  ");
            }
            write_inlines(format, dialect, inlines, output)?;
        }
    }
    Ok(())
}

fn write_list(
    format: &str,
    dialect: Dialect,
    items: &[Vec<Block>],
    ordered: Option<ListAttributes>,
    level: usize,
    depth: usize,
    output: &mut String,
) -> Result<(), FormatError> {
    if items.is_empty() {
        return Err(unsupported(format, "empty lists are unsupported"));
    }
    if depth > 16 {
        return Err(unsupported(format, "nested list depth exceeds 16 levels"));
    }
    if let Some(attributes) = ordered {
        if attributes.start != 1
            || attributes.style != ListNumberStyle::Decimal
            || attributes.delimiter != ListNumberDelimiter::Period
        {
            return Err(unsupported(
                format,
                "only default decimal ordered lists are supported",
            ));
        }
        output.push_str("[arabic]\n");
    }
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            output.push('\n');
        }
        let Some((first, nested_blocks)) = item.split_first() else {
            return Err(unsupported(format, "empty list items are unsupported"));
        };
        output.push_str(&if ordered.is_some() {
            ".".repeat(level)
        } else {
            "*".repeat(level)
        });
        output.push(' ');
        let (Block::Plain(inlines) | Block::Para(inlines)) = first else {
            return Err(unsupported(
                format,
                "list items must start with one plain paragraph",
            ));
        };
        write_inlines(format, dialect, inlines, output)?;
        for nested in nested_blocks {
            output.push('\n');
            match nested {
                Block::BulletList(children) => write_list(
                    format,
                    dialect,
                    children,
                    None,
                    if ordered.is_none() { level + 1 } else { 1 },
                    depth + 1,
                    output,
                )?,
                Block::OrderedList(attributes, children) => write_list(
                    format,
                    dialect,
                    children,
                    Some(*attributes),
                    if ordered.is_some() { level + 1 } else { 1 },
                    depth + 1,
                    output,
                )?,
                _ => {
                    return Err(unsupported(
                        format,
                        "list items may contain only a plain paragraph and nested lists",
                    ));
                }
            }
        }
    }
    Ok(())
}

fn write_table(format: &str, table: &Table, output: &mut String) -> Result<(), FormatError> {
    let supported = !table.columns.is_empty()
        && supported_column_widths(&table.columns)
        && attr_is_empty(&table.attr)
        && (table.caption.long.is_empty() || simple_table_caption(&table.caption.long).is_some())
        && attr_is_empty(&table.head.attr)
        && table.head.rows.len() == 1
        && table.bodies.len() == 1
        && attr_is_empty(&table.bodies[0].attr)
        && table.bodies[0].row_head_columns == 0
        && table.bodies[0].intermediate_head.is_empty()
        && attr_is_empty(&table.foot.attr);
    if !supported {
        return Err(unsupported(
            format,
            "tables require whole-percent relative widths totaling at most 100%, a simple single-paragraph caption, one header row, and a single simple body",
        ));
    }
    let header = &table.head.rows[0];
    if !attr_is_empty(&header.attr)
        || !simple_table_row(&header.cells, table.columns.len())
        || !table.bodies[0].body_rows.iter().all(|row| {
            attr_is_empty(&row.attr) && simple_table_row(&row.cells, table.columns.len())
        })
        || !table.foot.rows.iter().all(|row| {
            attr_is_empty(&row.attr) && simple_table_row(&row.cells, table.columns.len())
        })
    {
        return Err(unsupported(
            format,
            "unsupported table row or cell attributes",
        ));
    }
    if let Some(caption) = simple_table_caption(&table.caption.long) {
        output.push('.');
        for inline in caption {
            match inline {
                Inline::Str(text) => write_safe_text(format, text, output)?,
                Inline::Space | Inline::SoftBreak => output.push(' '),
                _ => unreachable!("simple_table_caption permits only plain text"),
            }
        }
        output.push('\n');
    }
    let total_width: f64 = table.columns.iter().filter_map(|column| column.width).sum();
    output.push('[');
    if total_width > 0.0 {
        output.push_str("width=\"");
        output.push_str(&format_percent(total_width * 100.0));
        output.push_str("%\",");
    }
    output.push_str("cols=\"");
    for (index, column) in table.columns.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        if let Some(width) = column.width {
            output.push_str(&format_percent(width / total_width * 100.0));
            output.push('%');
        }
        output.push_str(match column.alignment {
            Alignment::Default => "",
            Alignment::Left => "<",
            Alignment::Right => ">",
            Alignment::Center => "^",
        });
    }
    output.push_str("\",options=\"header");
    if !table.foot.rows.is_empty() {
        output.push_str(",footer");
    }
    output.push_str("\",]\n|===\n");
    write_table_row(format, &header.cells, output)?;
    output.push('\n');
    for row in &table.bodies[0].body_rows {
        write_table_row(format, &row.cells, output)?;
        output.push('\n');
    }
    for row in &table.foot.rows {
        write_table_row(format, &row.cells, output)?;
        output.push('\n');
    }
    output.push_str("|===");
    Ok(())
}

fn simple_table_caption(blocks: &[Block]) -> Option<&[Inline]> {
    let inlines = match blocks {
        [Block::Plain(inlines) | Block::Para(inlines)] if !inlines.is_empty() => inlines,
        _ => return None,
    };
    inlines
        .iter()
        .all(|inline| match inline {
            Inline::Str(text) => text.chars().all(safe_text_character),
            Inline::Space | Inline::SoftBreak => true,
            _ => false,
        })
        .then_some(inlines)
}

fn supported_column_widths(columns: &[folio_core::model::ColumnSpec]) -> bool {
    let has_widths = columns.iter().any(|column| column.width.is_some());
    let total_width: f64 = columns.iter().filter_map(|column| column.width).sum();
    !has_widths
        || (total_width.is_finite()
            && total_width > 0.0
            && total_width <= 1.0
            && is_whole_percent(total_width * 100.0)
            && columns.iter().all(|column| {
                column.width.is_none_or(|width| {
                    width.is_finite()
                        && width > 0.0
                        && is_whole_percent(width / total_width * 100.0)
                })
            }))
}

fn is_whole_percent(value: f64) -> bool {
    value.is_finite() && (value - value.round()).abs() < 1e-9
}

fn format_percent(value: f64) -> String {
    value.round().to_string()
}

fn simple_table_row(cells: &[folio_core::model::Cell], columns: usize) -> bool {
    let mut occupied_columns = 0usize;
    for cell in cells {
        if cell.row_span != 1 || cell.column_span < 1 || !attr_is_empty(&cell.attr) {
            return false;
        }
        occupied_columns = occupied_columns.saturating_add(cell.column_span as usize);
    }
    occupied_columns == columns
}

fn write_table_row(
    format: &str,
    cells: &[folio_core::model::Cell],
    output: &mut String,
) -> Result<(), FormatError> {
    for (index, cell) in cells.iter().enumerate() {
        if index > 0 {
            output.push(' ');
        }
        if cell.column_span > 1 {
            output.push_str(&format!("{}+", cell.column_span));
        }
        output.push_str(match cell.alignment {
            Alignment::Default => "",
            Alignment::Left => "<",
            Alignment::Right => ">",
            Alignment::Center => "^",
        });
        output.push('|');
        write_table_cell(format, &cell.blocks, output)?;
    }
    Ok(())
}

fn write_table_cell(
    format: &str,
    blocks: &[Block],
    output: &mut String,
) -> Result<(), FormatError> {
    match blocks {
        [] => Ok(()),
        [Block::Plain(inlines) | Block::Para(inlines)] => {
            for inline in inlines {
                match inline {
                    Inline::Str(text) => {
                        if !text.chars().all(|ch| safe_text_character(ch) || ch == '|') {
                            return Err(unsupported(format, "unsafe literal table cell text"));
                        }
                        for character in text.chars() {
                            if character == '|' {
                                output.push_str("{vbar}");
                            } else {
                                write_literal_character(character, output);
                            }
                        }
                    }
                    Inline::Space | Inline::SoftBreak => output.push(' '),
                    _ => return Err(unsupported(format, "unsupported inline in table cell")),
                }
            }
            Ok(())
        }
        _ => Err(unsupported(
            format,
            "table cells must contain at most one plain paragraph",
        )),
    }
}

fn attr_is_empty(attr: &folio_core::model::Attr) -> bool {
    attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty()
}

fn write_code_block(
    format: &str,
    attr: &folio_core::model::Attr,
    code: &str,
    output: &mut String,
) -> Result<(), FormatError> {
    // Pandoc's AsciiDoc writers ignore code-block key/value attributes, so
    // this projection drops them rather than forwarding unverified options.
    if !attr.identifier.is_empty() || attr.classes.len() > 1 {
        return Err(unsupported(
            format,
            "attributed code blocks are unsupported",
        ));
    }
    let language = attr.classes.first().map(String::as_str);
    if language.is_some_and(|value| !safe_language(value)) {
        return Err(unsupported(format, "unsafe source language attribute"));
    }
    let delimiter = if language.is_some() { "----" } else { "...." };
    if code.lines().any(|line| line == delimiter) {
        return Err(unsupported(
            format,
            "code block contains its AsciiDoc delimiter",
        ));
    }
    if let Some(language) = language {
        output.push_str("[source,");
        output.push_str(language);
        output.push_str("]\n----\n");
    } else {
        output.push_str("....\n");
    }
    output.push_str(code);
    if !code.ends_with('\n') {
        output.push('\n');
    }
    output.push_str(delimiter);
    Ok(())
}

fn safe_language(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
}

fn write_inline_math(
    format: &str,
    dialect: Dialect,
    math: &str,
    output: &mut String,
) -> Result<(), FormatError> {
    if math.is_empty() || !safe_math_text(math, false) {
        return Err(unsupported(format, "math contains unsupported TeX syntax"));
    }
    output.push_str("latexmath:[");
    if matches!(dialect, Dialect::Legacy) {
        output.push('$');
    }
    output.push_str(math);
    if matches!(dialect, Dialect::Legacy) {
        output.push('$');
    }
    output.push(']');
    Ok(())
}

fn write_display_math(
    format: &str,
    dialect: Dialect,
    math: &str,
    output: &mut String,
) -> Result<(), FormatError> {
    if math.is_empty() || !safe_math_text(math, true) || math.lines().any(|line| line == "++++") {
        return Err(unsupported(
            format,
            "display math contains unsupported TeX syntax",
        ));
    }
    output.push_str("[latexmath]\n++++\n");
    if matches!(dialect, Dialect::Legacy) {
        output.push_str("\\[");
    }
    output.push_str(math);
    if matches!(dialect, Dialect::Legacy) {
        output.push_str("\\]");
    }
    output.push_str("\n++++");
    Ok(())
}

fn safe_math_text(math: &str, multiline: bool) -> bool {
    math.chars().all(|ch| {
        ch.is_ascii_alphanumeric()
            || matches!(
                ch,
                ' ' | '+' | '-' | '=' | '*' | '/' | '(' | ')' | '^' | '_' | '.' | ','
            )
            || (multiline && ch == '\n')
    })
}

fn write_inlines(
    format: &str,
    dialect: Dialect,
    inlines: &[Inline],
    output: &mut String,
) -> Result<(), FormatError> {
    for inline in inlines {
        match inline {
            Inline::Str(text) => write_safe_text(format, text, output)?,
            Inline::RawInline(raw_format, content) if raw_format == "asciidoc" => {
                output.push_str(content)
            }
            Inline::RawInline(_, _) => {}
            Inline::Math(MathType::InlineMath, math) => {
                write_inline_math(format, dialect, math, output)?
            }
            Inline::Space | Inline::SoftBreak => output.push(' '),
            Inline::LineBreak => output.push_str(" +\n"),
            Inline::Span(attr, children)
                if attr.identifier.is_empty()
                    && attr.classes.len() == 1
                    && attr.classes[0] == "todo"
                    && attr.key_values.is_empty()
                    && matches!(children.as_slice(), [Inline::Str(_)]) =>
            {
                let [Inline::Str(text)] = children.as_slice() else {
                    unreachable!("the match guard restricts TODO spans to one string")
                };
                output.push_str("[.todo]#");
                write_safe_text(format, text, output)?;
                output.push('#');
            }
            Inline::Emph(children) | Inline::Strong(children) => {
                let marker = if matches!(inline, Inline::Emph(_)) {
                    '_'
                } else {
                    '*'
                };
                if children.is_empty() {
                    return Err(unsupported(format, "empty emphasis is unsupported"));
                }
                output.push(marker);
                write_inlines(format, dialect, children, output)?;
                output.push(marker);
            }
            Inline::Quoted(quote_type, children) if matches!(children.as_slice(), [Inline::Str(text)] if !text.is_empty() && !text.contains('`') && !text.contains(if *quote_type == QuoteType::SingleQuote { '\'' } else { '"' })) =>
            {
                let (open, close) = match (dialect, quote_type) {
                    (Dialect::Legacy, QuoteType::SingleQuote) => ("`", "'"),
                    (Dialect::Legacy, QuoteType::DoubleQuote) => ("``", "''"),
                    (_, QuoteType::SingleQuote) => ("'`", "`'"),
                    (_, QuoteType::DoubleQuote) => ("\"`", "`\""),
                };
                output.push_str(open);
                let [Inline::Str(text)] = children.as_slice() else {
                    unreachable!("guard restricts quoted text to one string")
                };
                write_safe_text(format, text, output)?;
                output.push_str(close);
            }
            Inline::Superscript(children) | Inline::Subscript(children) if matches!(children.as_slice(), [Inline::Str(text)] if !text.is_empty() && !text.contains(if matches!(inline, Inline::Superscript(_)) { '^' } else { '~' })) =>
            {
                let marker = if matches!(inline, Inline::Superscript(_)) {
                    '^'
                } else {
                    '~'
                };
                output.push(marker);
                let [Inline::Str(text)] = children.as_slice() else {
                    unreachable!("guard restricts script to one string")
                };
                write_safe_text(format, text, output)?;
                output.push(marker);
            }
            Inline::SmallCaps(children) if matches!(children.as_slice(), [Inline::Str(text)] if !text.is_empty() && !text.contains('#')) =>
            {
                output.push_str("[smallcaps]#");
                let [Inline::Str(text)] = children.as_slice() else {
                    unreachable!("guard restricts small caps to one string")
                };
                write_safe_text(format, text, output)?;
                output.push('#');
            }
            Inline::Strikeout(children) | Inline::Underline(children) => {
                if children.is_empty() {
                    return Err(unsupported(format, "empty styled span is unsupported"));
                }
                output.push_str(if matches!(inline, Inline::Strikeout(_)) {
                    "[line-through]#"
                } else {
                    "[.underline]#"
                });
                write_inlines(format, dialect, children, output)?;
                output.push('#');
            }
            Inline::Note(blocks) => {
                let note = simple_note_inlines(blocks).ok_or_else(|| {
                    unsupported(
                        format,
                        "only one plain paragraph is supported in a footnote",
                    )
                })?;
                output.push_str("footnote:[");
                write_inlines(format, dialect, note, output)?;
                output.push(']');
            }
            Inline::Image(attr, alt, target)
                if attr_is_empty(attr)
                    && target.title.is_empty()
                    && safe_image_target(&target.url)
                    && !alt.is_empty() =>
            {
                output.push_str("image:");
                output.push_str(&target.url);
                output.push('[');
                write_inlines(format, dialect, alt, output)?;
                output.push(']');
            }
            Inline::Link(attr, label, target)
                if attr.identifier.is_empty()
                    && attr.classes.is_empty()
                    && attr.key_values.is_empty()
                    && target.title.is_empty()
                    && safe_link_target(&target.url)
                    && !label.is_empty()
                    && !label.iter().any(|item| matches!(item, Inline::Link(..))) =>
            {
                if target.url.starts_with('#') {
                    output.push_str("link:");
                }
                output.push_str(&target.url);
                output.push('[');
                write_inlines(format, dialect, label, output)?;
                output.push(']');
            }
            Inline::Code(attr, text)
                if attr.identifier.is_empty()
                    && attr.classes.is_empty()
                    && attr.key_values.is_empty()
                    && code_is_safe(text) =>
            {
                output.push('`');
                for ch in text.chars() {
                    if matches!(ch, '[' | ']') {
                        if matches!(dialect, Dialect::Modern) {
                            output.push_str("++");
                        }
                        output.push(ch);
                        if matches!(dialect, Dialect::Modern) {
                            output.push_str("++");
                        }
                    } else {
                        output.push(ch);
                    }
                }
                output.push('`');
            }
            _ => {
                return Err(unsupported(
                    format,
                    "unsupported inline or unsafe literal text",
                ));
            }
        }
    }
    Ok(())
}

fn simple_note_inlines(blocks: &[Block]) -> Option<&[Inline]> {
    let inlines = match blocks {
        [Block::Plain(inlines) | Block::Para(inlines)] if !inlines.is_empty() => inlines,
        _ => return None,
    };
    inlines
        .iter()
        .all(|inline| match inline {
            Inline::Str(text) => text.chars().all(safe_text_character),
            Inline::Space | Inline::SoftBreak => true,
            _ => false,
        })
        .then_some(inlines)
}

fn write_safe_text(format: &str, text: &str, output: &mut String) -> Result<(), FormatError> {
    if !text.chars().all(safe_text_character) {
        return Err(unsupported(
            format,
            "text contains characters outside the verified subset",
        ));
    }
    for character in text.chars() {
        write_literal_character(character, output);
    }
    Ok(())
}

fn write_literal_character(character: char, output: &mut String) {
    if matches!(character, '[' | ']' | '*' | '_' | '\\' | '#') {
        output.push_str("++");
        output.push(character);
        output.push_str("++");
    } else if character == '+' {
        output.push_str("{plus}");
    } else {
        output.push(character);
    }
}

fn safe_text_character(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
        || matches!(
            ch,
            ' ' | '.'
                | ','
                | '-'
                | ':'
                | '['
                | ']'
                | '*'
                | '_'
                | '\\'
                | '#'
                | '+'
                | '&'
                | ';'
                | '~'
                | '^'
                | '/'
        )
}

fn safe_link_target(url: &str) -> bool {
    safe_internal_target(url) || safe_https_url(url)
}

fn safe_image_target(url: &str) -> bool {
    safe_https_url(url)
        || (!url.is_empty()
            && !url.starts_with('/')
            && url
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..")
            && url
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '/' | '.' | '-' | '_' | '~')))
}

fn safe_https_url(url: &str) -> bool {
    url.starts_with("https://")
        && url.len() > "https://".len()
        && url
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ':' | '/' | '.' | '-' | '_' | '~'))
}

fn safe_internal_target(url: &str) -> bool {
    url.strip_prefix('#').is_some_and(safe_identifier)
}

fn safe_identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
}

fn code_is_safe(text: &str) -> bool {
    !text.is_empty()
        && !text.contains('`')
        && !text.contains('\n')
        && text
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '.' | ',' | '[' | ']'))
}

fn unsupported(format: &str, reason: &str) -> FormatError {
    FormatError::new(format, reason)
}
