//! Unregistered, deliberately narrow candidate for Pandoc's `native` writer.
//!
//! This implements only constructor forms checked byte-for-byte against the
//! pinned Pandoc 3.14 oracle. Root block-list wrapping is supported when every
//! item fits on one line; other pretty-printer layouts fail explicitly.
//!
//! The registered `native` reader lives in [`reader`].
mod east_asian;
mod haskell;
pub mod reader;

pub use reader::NativeReader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Alignment, Attr, Block, DiagnosticCode, Document, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MetaValue,
};
use folio_core::resource::ConversionContext;

const RIBBON_WIDTH: usize = 60;

pub struct NativeWriter;

impl Writer for NativeWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        if let Some(diagnostic) =
            context
                .validate_document(document)
                .into_iter()
                .find(|diagnostic| {
                    matches!(
                        diagnostic.code,
                        DiagnosticCode::NestingLimitExceeded | DiagnosticCode::NodeLimitExceeded
                    )
                })
        {
            return Err(FormatError::new("native", diagnostic.to_string()));
        }
        if options.standalone {
            let output = format_standalone(document)?;
            sink.write_main(output.as_bytes()).map_err(|error| {
                FormatError::new("native", format!("failed writing output: {error}"))
            })?;
            return Ok(());
        }
        let mut blocks = Vec::with_capacity(document.blocks.len());
        for block in &document.blocks {
            blocks.push(format_block(block)?);
        }

        let compact = if blocks.is_empty() {
            "[]".to_owned()
        } else {
            format!("[ {} ]", blocks.join(" , "))
        };
        let output = if compact.len() <= RIBBON_WIDTH {
            format!("{compact}\n")
        } else {
            if blocks.iter().any(|block| !fits_root_layout(block)) {
                return Err(unsupported(
                    "a wrapped block-list item exceeds the verified layout",
                ));
            }
            let mut output = String::from("[ ");
            output.push_str(&blocks[0]);
            output.push('\n');
            for block in &blocks[1..] {
                output.push_str(", ");
                output.push_str(block);
                output.push('\n');
            }
            output.push(']');
            output.push('\n');
            output
        };
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("native", format!("failed writing output: {error}")))
    }
}

fn format_standalone(document: &Document) -> Result<String, FormatError> {
    if document.metadata.is_empty() {
        if document.blocks.is_empty() {
            return Ok("Pandoc Meta { unMeta = fromList [] } []\n".to_owned());
        }
        if let [Block::Para(inlines)] = document.blocks.as_slice() {
            let block = format!("Para {}", format_inlines(inlines)?);
            let output = format!("Pandoc\n  Meta {{ unMeta = fromList [] }} [ {block} ]\n");
            if output.lines().all(|line| line.len() <= 80) {
                return Ok(output);
            }
        }
        return Err(unsupported(
            "standalone native output with empty metadata supports at most one bounded plain paragraph",
        ));
    }
    if document.metadata.len() > 1 {
        return format_standalone_string_metadata(document);
    }
    if document.metadata.len() != 1 || document.blocks.len() > 1 {
        return Err(unsupported(
            "standalone native output is supported only for an empty document or the pinned metadata/paragraph shapes",
        ));
    }
    let (metadata_key, metadata_value) = document
        .metadata
        .iter()
        .next()
        .expect("standalone metadata count was checked");
    if metadata_key == "author" {
        let MetaValue::String(author) = metadata_value else {
            return Err(unsupported(
                "standalone native author output supports one plain-string author only",
            ));
        };
        if !document.blocks.is_empty() {
            return Err(unsupported(
                "standalone native author output supports an empty body only",
            ));
        }
        return Ok(format!(
            "Pandoc\n  Meta\n    {{ unMeta =\n        fromList [ ( \"author\" , MetaString {} ) ]\n    }}\n  []\n",
            quoted(author, false)?
        ));
    }
    if let MetaValue::Bool(value) = metadata_value {
        if !document.blocks.is_empty() {
            return Err(unsupported(
                "standalone native boolean metadata output supports an empty body only",
            ));
        }
        let output = format!(
            "Pandoc\n  Meta {{ unMeta = fromList [ ( {} , MetaBool {} ) ] }}\n  []\n",
            quoted(metadata_key, false)?,
            if *value { "True" } else { "False" }
        );
        if output.lines().any(|line| line.len() > 80) {
            return Err(unsupported(
                "standalone native boolean metadata exceeds the verified wrapper layout",
            ));
        }
        return Ok(output);
    }
    if let MetaValue::List(values) = metadata_value {
        if !document.blocks.is_empty() || values.is_empty() || values.len() > 2 {
            return Err(unsupported(
                "standalone native list metadata supports one or two strings with an empty body",
            ));
        }
        let values = values
            .iter()
            .map(|value| match value {
                MetaValue::String(value) => Ok(format!("MetaString {}", quoted(value, false)?)),
                _ => Err(unsupported(
                    "standalone native list metadata supports plain strings only",
                )),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let list = format!("MetaList {}", format_list(&values));
        let key = quoted(metadata_key, false)?;
        let output = format!(
            "Pandoc\n  Meta\n    {{ unMeta =\n        fromList\n          [ ( {key}\n            , {list}\n            )\n          ]\n    }}\n  []\n"
        );
        if output.lines().any(|line| line.len() > 80) {
            return Err(unsupported(
                "standalone native list metadata exceeds the verified wrapper layout",
            ));
        }
        return Ok(output);
    }
    if metadata_key != "title" {
        return Err(unsupported(
            "standalone native output supports only the pinned title or author metadata shapes",
        ));
    }
    let title = match metadata_value {
        MetaValue::String(title) => format!("MetaString {}", quoted(title, false)?),
        MetaValue::Inlines(inlines) if is_plain_title_inlines(inlines) => {
            format!("MetaInlines {}", format_inlines(inlines)?)
        }
        _ => {
            return Err(unsupported(
                "standalone native output is supported only for a plain-string or single-string inline title",
            ));
        }
    };
    let body = if let Some(block) = document.blocks.first() {
        let Block::Para(inlines) = block else {
            return Err(unsupported(
                "standalone native output supports one plain-text paragraph only",
            ));
        };
        if !matches!(inlines.as_slice(), [Inline::Str(_)]) {
            return Err(unsupported(
                "standalone native output supports one plain-text paragraph only",
            ));
        }
        format_list(&[format_block(block)?])
    } else {
        "[]".to_owned()
    };
    let output = if matches!(metadata_value, MetaValue::Inlines(inlines) if inlines.len() > 1) {
        format!(
            "Pandoc\n  Meta\n    {{ unMeta =\n        fromList\n          [ ( \"title\"\n            , {title}\n            )\n          ]\n    }}\n  {body}\n"
        )
    } else if title.starts_with("MetaInlines ") {
        format!(
            "Pandoc\n  Meta\n    {{ unMeta =\n        fromList [ ( \"title\" , {title} ) ]\n    }}\n  {body}\n"
        )
    } else {
        format!("Pandoc\n  Meta {{ unMeta = fromList [ ( \"title\" , {title} ) ] }}\n  {body}\n")
    };
    if output.lines().any(|line| line.len() > 80) {
        return Err(unsupported(
            "standalone native output exceeds the verified wrapper layout",
        ));
    }
    Ok(output)
}

fn is_plain_title_inlines(inlines: &[Inline]) -> bool {
    !inlines.is_empty()
        && inlines.len() <= 5
        && inlines.iter().enumerate().all(|(index, inline)| {
            if index % 2 == 0 {
                matches!(inline, Inline::Str(_))
            } else {
                matches!(inline, Inline::Space)
            }
        })
}

fn format_standalone_string_metadata(document: &Document) -> Result<String, FormatError> {
    if document.metadata.len() > 4 || document.blocks.len() > 1 {
        return Err(unsupported(
            "standalone native multi-field metadata supports at most four fields and one paragraph",
        ));
    }
    let mut entries = Vec::with_capacity(document.metadata.len());
    for (key, value) in &document.metadata {
        let MetaValue::String(value) = value else {
            return Err(unsupported(
                "standalone native multi-field metadata supports plain strings only",
            ));
        };
        entries.push(format!(
            "( {} , MetaString {} )",
            quoted(key, false)?,
            quoted(value, false)?
        ));
    }
    let metadata = format!(
        "[ {}\n          {}\n          ]",
        entries[0],
        entries[1..]
            .iter()
            .map(|entry| format!(", {entry}"))
            .collect::<Vec<_>>()
            .join("\n          ")
    );
    let body = match document.blocks.as_slice() {
        [] => "[]".to_owned(),
        [Block::Para(inlines)] if matches!(inlines.as_slice(), [Inline::Str(_)]) => {
            format_list(&[format_block(&document.blocks[0])?])
        }
        _ => {
            return Err(unsupported(
                "standalone native multi-field metadata supports one plain-text paragraph only",
            ));
        }
    };
    let output = format!(
        "Pandoc\n  Meta\n    {{ unMeta =\n        fromList\n          {metadata}\n    }}\n  {body}\n"
    );
    if output.lines().any(|line| line.len() > 80) {
        return Err(unsupported(
            "standalone native multi-field metadata exceeds the verified wrapper layout",
        ));
    }
    Ok(output)
}

fn format_block(block: &Block) -> Result<String, FormatError> {
    let rendered = match block {
        Block::Plain(inlines) => format!("Plain {}", format_inlines(inlines)?),
        Block::Para(inlines) => match inlines.as_slice() {
            [Inline::Cite(citations, content)] => format_native_cite(citations, content)?,
            _ => format!("Para {}", format_inlines(inlines)?),
        },
        Block::Header(level, attr, inlines) => {
            let compact = format!(
                "Header {level} {} {}",
                format_attr(attr)?,
                format_inlines(inlines)?
            );
            if compact.len() > RIBBON_WIDTH {
                if !matches!(inlines.as_slice(), [Inline::Str(_)]) {
                    return Err(unsupported(
                        "wrapped headers support one plain-text title only",
                    ));
                }
                format!(
                    "Header\n    {level}\n    {}\n    {}",
                    format_attr_multiline(attr)?,
                    format_inlines(inlines)?
                )
            } else {
                compact
            }
        }
        Block::BlockQuote(blocks) => format!("BlockQuote {}", format_block_list(blocks)?),
        Block::Div(attr, blocks) => {
            let compact = format!("Div {} {}", format_attr(attr)?, format_block_list(blocks)?);
            if compact.len() > RIBBON_WIDTH {
                if !matches!(blocks.as_slice(), [Block::Para(inlines)] if matches!(inlines.as_slice(), [Inline::Str(_)]))
                {
                    return Err(unsupported(
                        "wrapped Div supports one plain-text paragraph only",
                    ));
                }
                format!(
                    "Div\n    {}\n    {}",
                    format_attr_multiline(attr)?,
                    format_block_list(blocks)?
                )
            } else {
                compact
            }
        }
        Block::BulletList(items) => format_bullet_list(items)?,
        Block::OrderedList(attributes, items) => format_ordered_list(attributes, items)?,
        Block::DefinitionList(entries) => format_definition_list(entries)?,
        Block::CodeBlock(attr, code) => {
            format!("CodeBlock {} {}", format_attr(attr)?, quoted(code, true)?)
        }
        Block::RawBlock(format, text) => format!(
            "RawBlock (Format {}) {}",
            quoted(format, false)?,
            quoted(text, true)?
        ),
        Block::LineBlock(lines) => {
            let lines = lines
                .iter()
                .map(|line| format_inlines(line))
                .collect::<Result<Vec<_>, _>>()?;
            format!("LineBlock {}", format_list(&lines))
        }
        Block::Table(table) => format_table(table)?,
        Block::HorizontalRule => "HorizontalRule".to_owned(),
        _ => {
            return Err(unsupported(
                "block constructor is outside the verified subset",
            ));
        }
    };
    let ribbon_width = if matches!(block, Block::Table(_)) {
        80
    } else {
        RIBBON_WIDTH
    };
    if rendered.contains('\n') {
        if rendered.lines().any(|line| line.len() > ribbon_width) {
            return Err(unsupported(
                "block constructor exceeds the verified multiline pretty-print layout",
            ));
        }
    } else if rendered.len() > RIBBON_WIDTH {
        return Err(unsupported(
            "block constructor exceeds the verified one-line pretty-print layout",
        ));
    }
    Ok(rendered)
}

fn fits_root_layout(block: &str) -> bool {
    block
        .lines()
        .all(|line| line.len() + 2 <= RIBBON_WIDTH || line.len() <= 80)
}

fn format_bullet_list(items: &[Vec<Block>]) -> Result<String, FormatError> {
    if items.is_empty() || items.len() > 3 {
        return Err(unsupported(
            "bullet lists are supported only with up to three pinned plain-text items",
        ));
    }
    let mut rendered_items = Vec::with_capacity(items.len());
    for item in items {
        if item.len() != 1 {
            return Err(unsupported(
                "bullet lists support one plain-text paragraph per item",
            ));
        }
        let Block::Plain(inlines) = &item[0] else {
            return Err(unsupported(
                "bullet lists support one plain-text paragraph per item",
            ));
        };
        if !matches!(inlines.as_slice(), [Inline::Str(_)]) {
            return Err(unsupported(
                "bullet lists support one plain-text paragraph per item",
            ));
        }
        rendered_items.push(format_list(&[format_block(&item[0])?]));
    }
    let item_list = format_list(&rendered_items);
    let rendered = if items.len() == 1 {
        format!("BulletList {item_list}")
    } else if format!("    {item_list}").len() <= RIBBON_WIDTH {
        format!("BulletList\n    {item_list}")
    } else {
        format!(
            "BulletList\n    [ {}\n    ]",
            rendered_items.join("\n    , ")
        )
    };
    if rendered.lines().any(|line| line.len() > RIBBON_WIDTH) {
        return Err(unsupported(
            "bullet list exceeds the verified pretty-print layout",
        ));
    }
    Ok(rendered)
}

fn format_ordered_list(
    attributes: &ListAttributes,
    items: &[Vec<Block>],
) -> Result<String, FormatError> {
    let verified_attributes = matches!(
        (attributes.start, attributes.style, attributes.delimiter),
        (1, ListNumberStyle::Decimal, ListNumberDelimiter::Period)
            | (
                2,
                ListNumberStyle::LowerRoman,
                ListNumberDelimiter::OneParen
            )
    );
    if !verified_attributes
        || items.is_empty()
        || items.len() > 3
        || items.iter().any(|item| item.len() != 1)
    {
        return Err(unsupported(
            "ordered lists are supported only for pinned numbering styles and plain-paragraph item shapes",
        ));
    }
    let mut rendered_items = Vec::with_capacity(items.len());
    for item in items {
        let Block::Para(inlines) = &item[0] else {
            return Err(unsupported(
                "ordered-list items support one plain-text paragraph each",
            ));
        };
        if !matches!(inlines.as_slice(), [Inline::Str(_)]) {
            return Err(unsupported(
                "ordered-list items support one plain-text paragraph each",
            ));
        }
        let block = format_block(&item[0])?;
        if block.contains('\n') {
            return Err(unsupported(
                "multiline blocks inside ordered lists are outside the verified layout subset",
            ));
        }
        rendered_items.push(format_list(&[block]));
    }
    let style = match attributes.style {
        ListNumberStyle::DefaultStyle => "DefaultStyle",
        ListNumberStyle::Example => "Example",
        ListNumberStyle::Decimal => "Decimal",
        ListNumberStyle::LowerRoman => "LowerRoman",
        ListNumberStyle::UpperRoman => "UpperRoman",
        ListNumberStyle::LowerAlpha => "LowerAlpha",
        ListNumberStyle::UpperAlpha => "UpperAlpha",
    };
    let delimiter = match attributes.delimiter {
        ListNumberDelimiter::DefaultDelim => "DefaultDelim",
        ListNumberDelimiter::Period => "Period",
        ListNumberDelimiter::OneParen => "OneParen",
        ListNumberDelimiter::TwoParens => "TwoParens",
    };
    let item_list = format_list(&rendered_items);
    let prefix = format!(
        "OrderedList\n    ( {} , {style} , {delimiter} )",
        attributes.start
    );
    let rendered = if items.len() == 1 {
        format!("{prefix} {item_list}")
    } else if format!("    {item_list}").len() <= RIBBON_WIDTH {
        format!("{prefix}\n    {item_list}")
    } else {
        format!("{prefix}\n    [ {}\n    ]", rendered_items.join("\n    , "))
    };
    if rendered.lines().any(|line| line.len() > RIBBON_WIDTH) {
        return Err(unsupported(
            "ordered list exceeds the verified multiline pretty-print layout",
        ));
    }
    Ok(rendered)
}

fn format_definition_list(
    entries: &[(Vec<Inline>, Vec<Vec<Block>>)],
) -> Result<String, FormatError> {
    if entries.is_empty() || entries.len() > 2 {
        return Err(unsupported(
            "definition lists are supported only for one or two pinned term-definition pairs",
        ));
    }
    let mut rendered_entries = Vec::with_capacity(entries.len());
    for (term, definitions) in entries {
        if !matches!(term.as_slice(), [Inline::Str(_)])
            || definitions.len() != 1
            || definitions[0].len() != 1
        {
            return Err(unsupported(
                "definition lists support one plain-text term and one plain-text definition only",
            ));
        }
        let Block::Plain(definition) = &definitions[0][0] else {
            return Err(unsupported(
                "definition lists support one plain-text term and one plain-text definition only",
            ));
        };
        if !matches!(definition.as_slice(), [Inline::Str(_)]) {
            return Err(unsupported(
                "definition lists support one plain-text term and one plain-text definition only",
            ));
        }
        let term = format_inlines(term)?;
        let definition = format_block(&definitions[0][0])?;
        let definitions = format_list(&[format_list(&[definition])]);
        rendered_entries.push(format!("( {term} , {definitions} )"));
    }
    let rendered = if rendered_entries.len() == 1 {
        format!("DefinitionList\n    [ {} ]", rendered_entries[0])
    } else {
        format!(
            "DefinitionList\n    [ {}\n    , {}\n    ]",
            rendered_entries[0], rendered_entries[1]
        )
    };
    if rendered.lines().any(|line| line.len() > RIBBON_WIDTH) {
        return Err(unsupported(
            "definition list exceeds the verified multiline pretty-print layout",
        ));
    }
    Ok(rendered)
}

fn format_table(table: &folio_core::model::Table) -> Result<String, FormatError> {
    let empty_attr = Attr::empty();
    if table.columns.is_empty()
        && table.caption.short.is_none()
        && table.caption.long.is_empty()
        && table.head.attr == empty_attr
        && table.head.rows.is_empty()
        && table.bodies.is_empty()
        && table.foot.attr == empty_attr
        && table.foot.rows.is_empty()
    {
        return Ok(format!(
            "Table\n    {}\n    (Caption Nothing [])\n    []\n    (TableHead ( \"\" , [] , [] ) [])\n    []\n    (TableFoot ( \"\" , [] , [] ) [])",
            format_attr(&table.attr)?
        ));
    }
    let supported = table
        .caption
        .short
        .as_ref()
        .is_none_or(|inlines| matches!(inlines.as_slice(), [Inline::Str(_)]))
        && table.caption.long.len() <= 1
        && table
            .caption
            .long
            .iter()
            .all(|block| matches!(block, Block::Plain(_) | Block::Para(_)))
        && !table.columns.is_empty()
        && table
            .columns
            .iter()
            .all(|column| column.alignment == Alignment::Default && column.width.is_none())
        && table.head.attr == empty_attr
        && !table.head.rows.is_empty()
        && table.head.rows.len() <= 2
        && table.bodies.len() == 1
        && table.foot.attr == empty_attr
        && table.foot.rows.len() <= 1;
    if !supported {
        return Err(unsupported(
            "native tables currently support default-width columns with one or two header rows and one or two body rows",
        ));
    }
    let header = &table.head.rows[0];
    let body = &table.bodies[0];
    if header.attr != empty_attr
        || table
            .head
            .rows
            .iter()
            .any(|row| row.attr != empty_attr || row.cells.len() != table.columns.len())
        || body.attr != empty_attr
        || body.row_head_columns != 0
        || !body.intermediate_head.is_empty()
        || body.body_rows.is_empty()
        || body.body_rows.len() > 2
        || body
            .body_rows
            .iter()
            .any(|row| row.attr != empty_attr || row.cells.len() != table.columns.len())
    {
        return Err(unsupported(
            "native tables currently support one or two header rows and one or two body rows matching the column count",
        ));
    }
    let table_attr = format_attr(&table.attr)?;
    let caption_blocks = table
        .caption
        .long
        .iter()
        .map(format_block)
        .collect::<Result<Vec<_>, _>>()?;
    let short_caption = match &table.caption.short {
        Some(inlines) => format!("(Just {})", format_inlines(inlines)?),
        None => "Nothing".to_owned(),
    };
    let caption = format!("(Caption {short_caption} {})", format_list(&caption_blocks));
    let columns = table
        .columns
        .iter()
        .map(|_| "( AlignDefault , ColWidthDefault )".to_owned())
        .collect::<Vec<_>>();
    let column_list = if columns.len() == 1 {
        format_list(&columns)
    } else {
        format!(
            "[ {}\n    {}\n    ]",
            columns[0],
            columns[1..]
                .iter()
                .map(|column| format!(", {column}"))
                .collect::<Vec<_>>()
                .join("\n    ")
        )
    };
    let header_fields_indent = if table
        .head
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .all(table_cell_is_single_plain_string)
    {
        15
    } else {
        16
    };
    let header = table
        .head
        .rows
        .iter()
        .map(|row| format_table_row(&row.cells, 11, 11, 11, header_fields_indent))
        .collect::<Result<Vec<_>, _>>()?
        .join("\n       , ");
    let body_cells_indent = 12;
    let body_close_indent = 12;
    let body_fields_indent = 16;
    let body = body
        .body_rows
        .iter()
        .map(|row| {
            format_table_row(
                &row.cells,
                12,
                body_cells_indent,
                body_close_indent,
                body_fields_indent,
            )
        })
        .collect::<Result<Vec<_>, _>>()?
        .join("\n        , ");
    let foot = if let Some(row) = table.foot.rows.first() {
        if row.attr != empty_attr || row.cells.len() != table.columns.len() {
            return Err(unsupported(
                "native table footer rows must match the table column count",
            ));
        }
        let foot_fields_indent = 15;
        let row = format_table_row(&row.cells, 11, 11, 11, foot_fields_indent)?;
        format!("(TableFoot\n       ( \"\" , [] , [] )\n       [ {row}\n       ])")
    } else {
        "(TableFoot ( \"\" , [] , [] ) [])".to_owned()
    };
    Ok(format!(
        "Table\n    {table_attr}\n    {caption}\n    {column_list}\n    (TableHead\n       ( \"\" , [] , [] )\n       [ {header}\n       ])\n    [ TableBody\n        ( \"\" , [] , [] )\n        (RowHeadColumns 0)\n        []\n        [ {body}\n        ]\n    ]\n    {foot}"
    ))
}

fn format_table_row(
    cells: &[folio_core::model::Cell],
    row_indentation: usize,
    cells_indentation: usize,
    cells_close_indentation: usize,
    cell_fields_indentation: usize,
) -> Result<String, FormatError> {
    let row_indent = " ".repeat(row_indentation);
    let cells_indent = " ".repeat(cells_indentation);
    let cells = cells
        .iter()
        .map(|cell| format_table_cell(cell, cell_fields_indentation))
        .collect::<Result<Vec<_>, _>>()?;
    let mut row = format!(
        "Row\n{row_indent}( \"\" , [] , [] )\n{cells_indent}[ {}",
        cells[0]
    );
    for cell in &cells[1..] {
        row.push_str(&format!("\n{cells_indent}, "));
        row.push_str(cell);
    }
    row.push_str(&format!("\n{}]", " ".repeat(cells_close_indentation)));
    Ok(row)
}

fn table_cell_is_single_plain_string(cell: &folio_core::model::Cell) -> bool {
    matches!(cell.blocks.as_slice(), [Block::Plain(inlines)] if matches!(inlines.as_slice(), [Inline::Str(_)]))
}

fn format_table_cell(
    cell: &folio_core::model::Cell,
    indentation: usize,
) -> Result<String, FormatError> {
    if cell.attr != Attr::empty()
        || cell.alignment != Alignment::Default
        || cell.row_span != 1
        || cell.column_span != 1
        || !matches!(cell.blocks.as_slice(), [Block::Plain(_)])
    {
        return Err(unsupported(
            "native table cells support one unspanned plain-text cell only",
        ));
    }
    let indent = " ".repeat(indentation);
    let content = match cell.blocks.as_slice() {
        [Block::Plain(inlines)] => {
            let flat = format!("[ Plain {} ]", format_inlines(inlines)?);
            if indentation + flat.len() <= RIBBON_WIDTH {
                flat
            } else {
                let open = format!("[ Plain {}", format_inlines(inlines)?);
                if indentation + open.len() > 80 {
                    return Err(unsupported(
                        "native table cell inline content exceeds the verified layout",
                    ));
                }
                format!("{open}\n{indent}]")
            }
        }
        _ => format_block_list(&cell.blocks)?,
    };
    Ok(format!(
        "Cell\n{indent}( \"\" , [] , [] )\n{indent}AlignDefault\n{indent}(RowSpan 1)\n{indent}(ColSpan 1)\n{indent}{content}"
    ))
}

fn format_block_list(blocks: &[Block]) -> Result<String, FormatError> {
    let blocks = blocks
        .iter()
        .map(format_block)
        .collect::<Result<Vec<_>, _>>()?;
    if blocks.iter().any(|block| block.contains('\n')) {
        return Err(unsupported(
            "multiline constructors nested in block lists are outside the verified layout subset",
        ));
    }
    let rendered = format_list(&blocks);
    if rendered.len() > RIBBON_WIDTH {
        return Err(unsupported(
            "nested block-list wrapping is outside the verified layout subset",
        ));
    }
    Ok(rendered)
}

fn format_native_cite(
    citations: &[folio_core::model::Citation],
    inlines: &[Inline],
) -> Result<String, FormatError> {
    if citations.is_empty() {
        return Err(unsupported(
            "native citation output requires at least one citation",
        ));
    }
    let citations = citations
        .iter()
        .map(|citation| {
            let mode = match citation.mode {
                folio_core::model::CitationMode::AuthorInText => "AuthorInText",
                folio_core::model::CitationMode::SuppressAuthor => "SuppressAuthor",
                folio_core::model::CitationMode::NormalCitation => "NormalCitation",
            };
            Ok(format!(
                "Citation\n            {{ citationId = {}\n            , citationPrefix = {}\n            , citationSuffix = {}\n            , citationMode = {mode}\n            , citationNoteNum = {}\n            , citationHash = {}\n            }}",
                quoted(&citation.id, false)?,
                format_inlines(&citation.prefix)?,
                format_inlines(&citation.suffix)?,
                citation.note_number,
                citation.hash,
            ))
        })
        .collect::<Result<Vec<_>, FormatError>>()?;
    Ok(format!(
        "Para\n    [ Cite\n        [ {}\n        ]\n        {}\n    ]",
        citations.join("\n        , "),
        format_inlines(inlines)?
    ))
}

fn format_inlines(inlines: &[Inline]) -> Result<String, FormatError> {
    let mut rendered = Vec::with_capacity(inlines.len());
    for inline in inlines {
        rendered.push(match inline {
            Inline::Str(text) => format!("Str {}", quoted(text, false)?),
            Inline::Space => "Space".to_owned(),
            Inline::SoftBreak => "SoftBreak".to_owned(),
            Inline::LineBreak => "LineBreak".to_owned(),
            Inline::Math(math_type, text) => format!(
                "Math {} {}",
                match math_type {
                    folio_core::model::MathType::InlineMath => "InlineMath",
                    folio_core::model::MathType::DisplayMath => "DisplayMath",
                },
                quoted(text, false)?
            ),
            Inline::RawInline(format, text) => format!(
                "RawInline (Format {}) {}",
                quoted(format, false)?,
                quoted(text, false)?
            ),
            Inline::Quoted(quote_type, children) => format!(
                "Quoted {} {}",
                match quote_type {
                    folio_core::model::QuoteType::SingleQuote => "SingleQuote",
                    folio_core::model::QuoteType::DoubleQuote => "DoubleQuote",
                },
                format_inlines(children)?
            ),
            Inline::Emph(children) => format!("Emph {}", format_inlines(children)?),
            Inline::Underline(children) => {
                format!("Underline {}", format_inlines(children)?)
            }
            Inline::Strong(children) => format!("Strong {}", format_inlines(children)?),
            Inline::Strikeout(children) => {
                format!("Strikeout {}", format_inlines(children)?)
            }
            Inline::Superscript(children) => {
                format!("Superscript {}", format_inlines(children)?)
            }
            Inline::Subscript(children) => format!("Subscript {}", format_inlines(children)?),
            Inline::SmallCaps(children) => format!("SmallCaps {}", format_inlines(children)?),
            Inline::Code(attr, text) => {
                format!("Code {} {}", format_attr(attr)?, quoted(text, false)?)
            }
            Inline::Link(attr, label, target) => format!(
                "Link {} {} ( {} , {} )",
                format_attr(attr)?,
                format_inlines(label)?,
                quoted(&target.url, false)?,
                quoted(&target.title, false)?
            ),
            Inline::Image(attr, alt, target) => format!(
                "Image {} {} ( {} , {} )",
                format_attr(attr)?,
                format_inlines(alt)?,
                quoted(&target.url, false)?,
                quoted(&target.title, false)?
            ),
            Inline::Span(attr, children) => {
                format!("Span {} {}", format_attr(attr)?, format_inlines(children)?)
            }
            Inline::Note(blocks) => format!("Note {}", format_block_list(blocks)?),
            _ => {
                return Err(unsupported(
                    "inline constructor is outside the verified subset",
                ));
            }
        });
    }
    Ok(format_list(&rendered))
}

fn format_attr_multiline(attr: &Attr) -> Result<String, FormatError> {
    let id = quoted(&attr.identifier, false)?;
    let classes = attr
        .classes
        .iter()
        .map(|class| quoted(class, false))
        .collect::<Result<Vec<_>, _>>()?;
    let key_values = attr
        .key_values
        .iter()
        .map(|(key, value)| {
            Ok(format!(
                "( {} , {} )",
                quoted(key, false)?,
                quoted(value, false)?
            ))
        })
        .collect::<Result<Vec<_>, FormatError>>()?;
    let classes = format_list(&classes);
    let key_values = format_list(&key_values);
    let rendered = format!("( {id}\n    , {classes}\n    , {key_values}\n    )");
    if rendered.lines().any(|line| line.len() > RIBBON_WIDTH) {
        return Err(unsupported(
            "header attributes exceed the verified multiline layout",
        ));
    }
    Ok(rendered)
}

fn format_attr(attr: &Attr) -> Result<String, FormatError> {
    let id = quoted(&attr.identifier, false)?;
    let classes = attr
        .classes
        .iter()
        .map(|class| quoted(class, false))
        .collect::<Result<Vec<_>, _>>()?;
    let key_values = attr
        .key_values
        .iter()
        .map(|(key, value)| {
            Ok(format!(
                "({} , {})",
                quoted(key, false)?,
                quoted(value, false)?
            ))
        })
        .collect::<Result<Vec<_>, FormatError>>()?;
    Ok(format!(
        "( {id} , {} , {} )",
        format_list(&classes),
        format_list(&key_values)
    ))
}

fn format_list(items: &[String]) -> String {
    if items.is_empty() {
        "[]".to_owned()
    } else {
        format!("[ {} ]", items.join(" , "))
    }
}

fn quoted(value: &str, allow_newline: bool) -> Result<String, FormatError> {
    let characters = value.chars().collect::<Vec<_>>();
    let mut output = String::from("\"");
    let mut previous_numeric_escape = false;
    for (index, character) in characters.iter().copied().enumerate() {
        if previous_numeric_escape && character.is_ascii_digit() {
            output.push_str("\\&");
        }
        previous_numeric_escape = false;
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' if allow_newline => output.push_str("\\n"),
            '\n' => {
                return Err(unsupported(
                    "newline is only supported in code-block strings",
                ));
            }
            '\t' => output.push_str("\\t"),
            '\r' => output.push_str("\\r"),
            character if control_escape(character).is_some() => {
                output.push('\\');
                output.push_str(control_escape(character).expect("checked as present"));
            }
            character if character.is_ascii_graphic() || character == ' ' => {
                output.push(character);
            }
            character => {
                output.push('\\');
                output.push_str(&(character as u32).to_string());
                previous_numeric_escape = true;
            }
        }
        if previous_numeric_escape
            && characters
                .get(index + 1)
                .is_some_and(|next| next.is_ascii_digit())
        {
            output.push_str("\\&");
            previous_numeric_escape = false;
        }
    }
    output.push('"');
    Ok(output)
}

fn control_escape(character: char) -> Option<&'static str> {
    Some(match character {
        '\0' => "NUL",
        '\u{1}' => "SOH",
        '\u{2}' => "STX",
        '\u{3}' => "ETX",
        '\u{4}' => "EOT",
        '\u{5}' => "ENQ",
        '\u{6}' => "ACK",
        '\u{7}' => "a",
        '\u{8}' => "b",
        '\u{9}' => "t",
        '\n' => "n",
        '\u{b}' => "v",
        '\u{c}' => "f",
        '\r' => "r",
        '\u{e}' => "SO",
        '\u{f}' => "SI",
        '\u{10}' => "DLE",
        '\u{11}' => "DC1",
        '\u{12}' => "DC2",
        '\u{13}' => "DC3",
        '\u{14}' => "DC4",
        '\u{15}' => "NAK",
        '\u{16}' => "SYN",
        '\u{17}' => "ETB",
        '\u{18}' => "CAN",
        '\u{19}' => "EM",
        '\u{1a}' => "SUB",
        '\u{1b}' => "ESC",
        '\u{1c}' => "FS",
        '\u{1d}' => "GS",
        '\u{1e}' => "RS",
        '\u{1f}' => "US",
        '\u{7f}' => "DEL",
        _ => return None,
    })
}

fn unsupported(message: &str) -> FormatError {
    FormatError::new("native", message)
}
