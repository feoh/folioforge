//! AsciiDoc writers for independently verified safe syntax.
//!
//! The writers implement an explicitly bounded, fail-closed projection: unsafe
//! or unsupported AST shapes return format errors rather than guessed output.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Alignment, Block, Document, Inline, ListAttributes, ListNumberStyle, MathType, QuoteType, Table,
};
use folio_core::resource::ConversionContext;

mod reader;
pub use reader::{AsciiDocReader, MAX_SOURCE_BYTES};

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
    let mut normalized_document = document.clone();
    let mut replacements = Vec::new();
    let mut identifiers = Vec::new();
    collect_safe_heading_ids(&normalized_document.blocks, &mut identifiers);
    normalize_heading_ids(
        &mut normalized_document.blocks,
        &mut replacements,
        &mut identifiers,
        format,
    )?;
    rewrite_anchor_links(&mut normalized_document.blocks, &replacements);
    let document = &normalized_document;
    let mut output = String::new();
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
                0,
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
                    0,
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
            Block::Table(table) => write_table(format, dialect, table, &mut output)?,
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
            Block::BulletList(items) => write_list(
                format,
                dialect,
                items,
                None,
                ListOptions {
                    level: 1,
                    depth: 1,
                    wrap: if options.wrap == crate::writer::WrapMode::Preserve {
                        crate::writer::WrapMode::Preserve
                    } else {
                        crate::writer::WrapMode::None
                    },
                },
                &mut output,
            )?,
            Block::OrderedList(attributes, items) => write_list(
                format,
                dialect,
                items,
                Some(*attributes),
                ListOptions {
                    level: 1,
                    depth: 1,
                    wrap: if options.wrap == crate::writer::WrapMode::Preserve {
                        crate::writer::WrapMode::Preserve
                    } else {
                        crate::writer::WrapMode::None
                    },
                },
                &mut output,
            )?,
            Block::Header(level, attr, inlines)
                if (1..=6).contains(level)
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
    let output =
        if options.standalone || options.template != crate::template::TemplateOptions::default() {
            options
                .template
                .render(
                    document,
                    &output,
                    format,
                    options.standalone,
                    escape_template_text,
                )
                .map_err(|error| FormatError::new(format, error.to_string()))?
        } else {
            output
        };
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
                if (attr_is_empty(image_attr) || image_alignment_is_ignored(image_attr))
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
    prefix_width: usize,
    output: &mut String,
) -> Result<(), FormatError> {
    let mut line_width = prefix_width;
    let mut has_token = false;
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
            if has_token {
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
            has_token = true;
        }
        token_start = separator.saturating_add(1);
    }
    Ok(())
}

fn escape_template_text(text: &str) -> String {
    let mut escaped = String::new();
    for character in text.chars() {
        if character == '\n' || character == '\r' {
            escaped.push(' ');
        } else if character == '|' {
            escaped.push_str("{vbar}");
        } else if safe_text_character(character) {
            write_literal_character(character, &mut escaped);
        } else {
            escaped.push_str("++");
            escaped.push(character);
            escaped.push_str("++");
        }
    }
    escaped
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

fn collect_safe_heading_ids(blocks: &[Block], identifiers: &mut Vec<String>) {
    for block in blocks {
        match block {
            Block::Header(_, attr, _) if safe_identifier(&attr.identifier) => {
                identifiers.push(attr.identifier.clone());
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                collect_safe_heading_ids(children, identifiers);
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    collect_safe_heading_ids(item, identifiers);
                }
            }
            Block::DefinitionList(items) => {
                for (_, definitions) in items {
                    for definition in definitions {
                        collect_safe_heading_ids(definition, identifiers);
                    }
                }
            }
            Block::Table(table) => {
                for row in table
                    .head
                    .rows
                    .iter()
                    .chain(table.bodies.iter().flat_map(|body| {
                        body.intermediate_head.iter().chain(body.body_rows.iter())
                    }))
                    .chain(table.foot.rows.iter())
                {
                    for cell in &row.cells {
                        collect_safe_heading_ids(&cell.blocks, identifiers);
                    }
                }
            }
            Block::Figure(_, caption, children) => {
                collect_safe_heading_ids(&caption.long, identifiers);
                collect_safe_heading_ids(children, identifiers);
            }
            Block::Plain(_)
            | Block::Para(_)
            | Block::LineBlock(_)
            | Block::CodeBlock(_, _)
            | Block::RawBlock(_, _)
            | Block::HorizontalRule
            | Block::Header(_, _, _) => {}
        }
    }
}

fn normalize_heading_ids(
    blocks: &mut [Block],
    replacements: &mut Vec<(String, String)>,
    identifiers: &mut Vec<String>,
    format: &str,
) -> Result<(), FormatError> {
    for block in blocks {
        match block {
            Block::Header(_, attr, _) => {
                if !attr.identifier.is_empty() && !safe_identifier(&attr.identifier) {
                    let original = attr.identifier.clone();
                    let base = slug_identifier(&original);
                    if base.is_empty() {
                        return Err(unsupported(
                            format,
                            "header ID cannot be mapped to a safe AsciiDoc ID",
                        ));
                    }
                    let mut candidate = base.clone();
                    let mut suffix = 2;
                    while identifiers.iter().any(|used| used == &candidate) {
                        candidate = format!("{base}-{suffix}");
                        suffix += 1;
                    }
                    identifiers.push(candidate.clone());
                    replacements.push((original, candidate.clone()));
                    attr.identifier = candidate;
                } else if !attr.identifier.is_empty() {
                    identifiers.push(attr.identifier.clone());
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                normalize_heading_ids(children, replacements, identifiers, format)?;
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    normalize_heading_ids(item, replacements, identifiers, format)?;
                }
            }
            Block::DefinitionList(items) => {
                for (_, definitions) in items {
                    for definition in definitions {
                        normalize_heading_ids(definition, replacements, identifiers, format)?;
                    }
                }
            }
            Block::Table(table) => {
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        normalize_heading_ids(&mut cell.blocks, replacements, identifiers, format)?;
                    }
                }
            }
            Block::Figure(_, caption, children) => {
                normalize_heading_ids(&mut caption.long, replacements, identifiers, format)?;
                normalize_heading_ids(children, replacements, identifiers, format)?;
            }
            Block::Plain(_)
            | Block::Para(_)
            | Block::LineBlock(_)
            | Block::CodeBlock(_, _)
            | Block::RawBlock(_, _)
            | Block::HorizontalRule => {}
        }
    }
    Ok(())
}

fn slug_identifier(value: &str) -> String {
    let mut slug = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

fn rewrite_anchor_links(blocks: &mut [Block], replacements: &[(String, String)]) {
    fn inline(inlines: &mut [Inline], replacements: &[(String, String)]) {
        for item in inlines {
            match item {
                Inline::Link(_, children, target) => {
                    if let Some(id) = target.url.strip_prefix('#')
                        && let Some((_, replacement)) =
                            replacements.iter().find(|(old, _)| old == id)
                    {
                        target.url = format!("#{replacement}");
                    }
                    inline(children, replacements);
                }
                Inline::Emph(children)
                | Inline::Underline(children)
                | Inline::Strong(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children)
                | Inline::Quoted(_, children)
                | Inline::Cite(_, children)
                | Inline::Image(_, children, _)
                | Inline::Span(_, children) => inline(children, replacements),
                Inline::Note(children) => rewrite_anchor_links(children, replacements),
                _ => {}
            }
        }
    }
    for block in blocks {
        match block {
            Block::Plain(xs) | Block::Para(xs) | Block::Header(_, _, xs) => {
                inline(xs, replacements)
            }
            Block::LineBlock(lines) => lines.iter_mut().for_each(|line| inline(line, replacements)),
            Block::BlockQuote(children) | Block::Div(_, children) => {
                rewrite_anchor_links(children, replacements)
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                items
                    .iter_mut()
                    .for_each(|item| rewrite_anchor_links(item, replacements));
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    inline(term, replacements);
                    definitions
                        .iter_mut()
                        .for_each(|definition| rewrite_anchor_links(definition, replacements));
                }
            }
            Block::Table(table) => {
                rewrite_anchor_links(&mut table.caption.long, replacements);
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        rewrite_anchor_links(&mut cell.blocks, replacements);
                    }
                }
            }
            Block::Figure(_, caption, children) => {
                rewrite_anchor_links(&mut caption.long, replacements);
                rewrite_anchor_links(children, replacements);
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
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
        write_paragraph_inlines(format, dialect, inlines, wrap, columns, 0, output)?;
    }
    output.push_str("\n____");
    Ok(())
}

fn render_fragment(
    format: &str,
    dialect: Dialect,
    blocks: &[Block],
    wrap: crate::writer::WrapMode,
    columns: usize,
) -> Result<String, FormatError> {
    let document = Document {
        blocks: blocks.to_vec(),
        ..Document::empty()
    };
    let options = FormatOptions {
        wrap,
        columns,
        ..FormatOptions::default()
    };
    let mut output = crate::registry::BufferedOutput::default();
    write_document(format, dialect, &document, &options, &mut output)?;
    String::from_utf8(output.main).map_err(|error| {
        FormatError::new(format, format!("writer produced invalid UTF-8: {error}"))
    })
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
    if !attr.identifier.is_empty() && !safe_identifier(&attr.identifier) {
        return Err(unsupported(format, "unsafe div ID"));
    }
    let role = match attr.classes.as_slice() {
        [class] if class == "note" => Some(("NOTE", "====")),
        [class] if class == "tip" => Some(("TIP", "====")),
        [class] if class == "important" => Some(("IMPORTANT", "====")),
        [class] if class == "warning" => Some(("WARNING", "====")),
        [class] if class == "caution" => Some(("CAUTION", "====")),
        [class] if class == "sidebar" => Some(("SIDEBAR", "****")),
        _ => None,
    };
    let body = render_fragment(format, dialect, blocks, wrap, columns)?;
    let body = body.trim_end_matches('\n');
    if !attr.identifier.is_empty() {
        output.push_str("[[");
        output.push_str(&attr.identifier);
        output.push_str("]]\n");
    }
    if let Some((label, delimiter)) = role {
        output.push('[');
        output.push_str(label);
        output.push_str("]\n");
        output.push_str(delimiter);
        output.push('\n');
    }
    output.push_str(body);
    if let Some((_, delimiter)) = role {
        output.push('\n');
        output.push_str(delimiter);
    }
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
        let mut first_paragraph = true;
        for definition in definitions {
            if definition.is_empty() {
                return Err(unsupported(format, "definitions must not be empty"));
            }
            for block in definition {
                let (Block::Plain(inlines) | Block::Para(inlines)) = block else {
                    return Err(unsupported(
                        format,
                        "definitions must contain only plain paragraphs",
                    ));
                };
                if !first_paragraph {
                    output.push_str("\n  +\n  ");
                }
                write_inlines(format, dialect, inlines, output)?;
                first_paragraph = false;
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct ListOptions {
    level: usize,
    depth: usize,
    wrap: crate::writer::WrapMode,
}

fn write_list(
    format: &str,
    dialect: Dialect,
    items: &[Vec<Block>],
    ordered: Option<ListAttributes>,
    options: ListOptions,
    output: &mut String,
) -> Result<(), FormatError> {
    let ListOptions { level, depth, wrap } = options;
    if items.is_empty() {
        return Err(unsupported(format, "empty lists are unsupported"));
    }
    if depth > 16 {
        return Err(unsupported(format, "nested list depth exceeds 16 levels"));
    }
    if let Some(attributes) = ordered {
        let style = match attributes.style {
            ListNumberStyle::DefaultStyle | ListNumberStyle::Example => None,
            ListNumberStyle::Decimal => Some("arabic"),
            ListNumberStyle::LowerRoman => Some("lowerroman"),
            ListNumberStyle::UpperRoman => Some("upperroman"),
            ListNumberStyle::LowerAlpha => Some("loweralpha"),
            ListNumberStyle::UpperAlpha => Some("upperalpha"),
        };
        if attributes.start < 1 {
            return Err(unsupported(format, "ordered-list start must be positive"));
        }
        if style.is_some() || attributes.start != 1 {
            output.push('[');
            if let Some(style) = style {
                output.push_str(style);
            }
            if attributes.start != 1 {
                if style.is_some() {
                    output.push_str(", ");
                }
                output.push_str("start=");
                output.push_str(&attributes.start.to_string());
            }
            output.push_str("]\n");
        }
    }
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            output.push('\n');
        }
        let Some((first, nested_blocks)) = item.split_first() else {
            return Err(unsupported(format, "empty list items are unsupported"));
        };
        let marker = if ordered.is_some() {
            ".".repeat(level)
        } else {
            "*".repeat(level)
        };
        output.push_str(&marker);
        output.push(' ');
        let (Block::Plain(inlines) | Block::Para(inlines)) = first else {
            output.push_str("+\n");
            output.push_str(render_fragment(format, dialect, item, wrap, 0)?.trim_end());
            continue;
        };
        write_paragraph_inlines(
            format,
            dialect,
            inlines,
            wrap,
            0,
            marker.chars().count() + 1,
            output,
        )?;
        let mut previous_block_was_paragraph = false;
        for nested in nested_blocks {
            match nested {
                Block::Plain(inlines) | Block::Para(inlines) => {
                    output.push_str("\n+\n");
                    write_paragraph_inlines(format, dialect, inlines, wrap, 0, 0, output)?;
                    previous_block_was_paragraph = true;
                }
                Block::CodeBlock(attr, code) => {
                    output.push_str("\n+\n");
                    write_code_block(format, attr, code, output)?;
                    previous_block_was_paragraph = false;
                }
                Block::BulletList(children) => {
                    output.push_str(if previous_block_was_paragraph {
                        "\n\n"
                    } else {
                        "\n"
                    });
                    previous_block_was_paragraph = false;
                    write_list(
                        format,
                        dialect,
                        children,
                        None,
                        ListOptions {
                            level: if ordered.is_none() { level + 1 } else { 1 },
                            depth: depth + 1,
                            wrap,
                        },
                        output,
                    )?;
                }
                Block::OrderedList(attributes, children) => {
                    output.push_str(if previous_block_was_paragraph {
                        "\n\n"
                    } else {
                        "\n"
                    });
                    previous_block_was_paragraph = false;
                    write_list(
                        format,
                        dialect,
                        children,
                        Some(*attributes),
                        ListOptions {
                            level: if ordered.is_some() { level + 1 } else { 1 },
                            depth: depth + 1,
                            wrap,
                        },
                        output,
                    )?;
                }
                block => {
                    output.push_str("\n+\n");
                    output.push_str(
                        render_fragment(format, dialect, std::slice::from_ref(block), wrap, 0)?
                            .trim_end(),
                    );
                    previous_block_was_paragraph = false;
                }
            }
        }
    }
    Ok(())
}

fn write_table(
    format: &str,
    dialect: Dialect,
    table: &Table,
    output: &mut String,
) -> Result<(), FormatError> {
    let inferred_header = table.head.rows.is_empty();
    let inferred_header_row = inferred_header
        .then(|| table.bodies.first().and_then(|body| body.body_rows.first()))
        .flatten();
    let header_rows = if table.head.rows.is_empty() {
        inferred_header_row.map_or(&[][..], std::slice::from_ref)
    } else {
        &table.head.rows
    };
    let supported = !table.columns.is_empty()
        && supported_column_widths(&table.columns)
        && (table.caption.long.is_empty() || simple_table_caption(&table.caption.long).is_some())
        && !header_rows.is_empty()
        && !table.bodies.is_empty();
    if !supported {
        return Err(unsupported(
            format,
            "tables require whole-percent relative widths totaling at most 100%, a simple single-paragraph caption, header rows, and simple bodies",
        ));
    }
    if !simple_table_rows(header_rows.iter(), table.columns.len())
        || !table.bodies.iter().enumerate().all(|(body_index, body)| {
            simple_table_rows(
                body.intermediate_head
                    .iter()
                    .chain(
                        body.body_rows
                            .iter()
                            .enumerate()
                            .filter_map(|(row_index, row)| {
                                (!(inferred_header && body_index == 0 && row_index == 0))
                                    .then_some(row)
                            }),
                    ),
                table.columns.len(),
            )
        })
        || !simple_table_rows(table.foot.rows.iter(), table.columns.len())
    {
        return Err(unsupported(
            format,
            "table rows must fill the declared columns and cell spans must fit their row groups",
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
    for row in header_rows {
        write_table_row(format, dialect, &row.cells, output)?;
        output.push('\n');
    }
    for (body_index, body) in table.bodies.iter().enumerate() {
        for row in &body.intermediate_head {
            write_table_row(format, dialect, &row.cells, output)?;
            output.push('\n');
        }
        for (row_index, row) in body.body_rows.iter().enumerate() {
            if inferred_header && body_index == 0 && row_index == 0 {
                continue;
            }
            write_table_row(format, dialect, &row.cells, output)?;
            output.push('\n');
        }
    }
    for row in &table.foot.rows {
        write_table_row(format, dialect, &row.cells, output)?;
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
    if !has_widths {
        return true;
    }
    if !total_width.is_finite() || total_width <= 0.0 || total_width > 1.0 {
        return false;
    }
    let percentages = columns
        .iter()
        .filter_map(|column| column.width)
        .map(|width| {
            if !width.is_finite() || width <= 0.0 {
                return None;
            }
            let percentage = (width / total_width * 100.0).round();
            (percentage >= 1.0).then_some(percentage as usize)
        })
        .collect::<Option<Vec<_>>>();
    let Some(percentages) = percentages else {
        return false;
    };
    columns.iter().any(|column| column.width.is_none())
        || (99..=101).contains(&percentages.iter().sum::<usize>())
}

fn format_percent(value: f64) -> String {
    value.round().to_string()
}

fn simple_table_rows<'a>(
    rows: impl IntoIterator<Item = &'a folio_core::model::Row>,
    columns: usize,
) -> bool {
    let mut pending_row_spans = vec![0usize; columns];
    for row in rows {
        let mut occupied = pending_row_spans
            .iter()
            .map(|span| *span > 0)
            .collect::<Vec<_>>();
        let mut next_row_spans = pending_row_spans
            .iter()
            .map(|span| span.saturating_sub(1))
            .collect::<Vec<_>>();
        let mut cursor = 0usize;
        for cell in &row.cells {
            let (Ok(row_span), Ok(column_span)) = (
                usize::try_from(cell.row_span),
                usize::try_from(cell.column_span),
            ) else {
                return false;
            };
            if row_span == 0 || column_span == 0 {
                return false;
            }
            while cursor + column_span <= columns
                && occupied[cursor..cursor + column_span]
                    .iter()
                    .any(|used| *used)
            {
                cursor += 1;
            }
            if cursor + column_span > columns {
                return false;
            }
            for column in cursor..cursor + column_span {
                occupied[column] = true;
                if row_span > 1 {
                    next_row_spans[column] = row_span - 1;
                }
            }
            cursor += column_span;
        }
        if occupied.iter().any(|used| !used) {
            return false;
        }
        pending_row_spans = next_row_spans;
    }
    pending_row_spans.iter().all(|span| *span == 0)
}

fn write_table_row(
    format: &str,
    dialect: Dialect,
    cells: &[folio_core::model::Cell],
    output: &mut String,
) -> Result<(), FormatError> {
    let mut previous_cell_has_complex_blocks = false;
    for (index, cell) in cells.iter().enumerate() {
        if index > 0 && !previous_cell_has_complex_blocks {
            output.push(' ');
        }
        match (cell.column_span > 1, cell.row_span > 1) {
            (true, true) => output.push_str(&format!("{}.{}+", cell.column_span, cell.row_span)),
            (true, false) => output.push_str(&format!("{}+", cell.column_span)),
            (false, true) => output.push_str(&format!(".{}+", cell.row_span)),
            (false, false) => {}
        }
        output.push_str(match cell.alignment {
            Alignment::Default => "",
            Alignment::Left => "<",
            Alignment::Right => ">",
            Alignment::Center => "^",
        });
        previous_cell_has_complex_blocks =
            cell.blocks.len() > 1 || matches!(cell.blocks.as_slice(), [Block::CodeBlock(..)]);
        write_table_cell(
            format,
            dialect,
            &cell.blocks,
            index + 1 == cells.len(),
            output,
        )?;
    }
    Ok(())
}

fn write_table_cell(
    format: &str,
    dialect: Dialect,
    blocks: &[Block],
    is_last_cell: bool,
    output: &mut String,
) -> Result<(), FormatError> {
    match blocks {
        [] => output.push('|'),
        [Block::Plain(inlines) | Block::Para(inlines)] => {
            output.push('|');
            write_inlines_with_table_context(format, dialect, inlines, true, output)?;
        }
        [Block::CodeBlock(attr, code)] => {
            output.push_str("a|\n");
            write_code_block(format, attr, code, output)?;
            output.push_str(if is_last_cell { "\n" } else { "\n\n" });
        }
        blocks
            if blocks.len() > 1
                && blocks.iter().all(|block| {
                    matches!(block, Block::Plain(inlines) | Block::Para(inlines) if !inlines.is_empty())
                }) =>
        {
            output.push_str("a|\n");
            for (index, block) in blocks.iter().enumerate() {
                let (Block::Plain(inlines) | Block::Para(inlines)) = block else {
                    unreachable!("guard requires paragraph blocks")
                };
                write_inlines_with_table_context(format, dialect, inlines, true, output)?;
                if index + 1 < blocks.len() || !is_last_cell {
                    output.push_str("\n\n");
                } else {
                    output.push('\n');
                }
            }
        }
        _ => {
            return Err(unsupported(
                format,
                "table cells must contain plain paragraphs",
            ));
        }
    }
    Ok(())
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
    // Pandoc ignores code-block IDs and key/value attributes. The `numberLines`
    // class selects the source block's line-number option.
    let classes = attr
        .classes
        .iter()
        .filter(|class| class.as_str() != "numberLines");
    if attr.classes.iter().any(|class| !safe_language(class)) {
        return Err(unsupported(format, "unsafe source language attribute"));
    }
    let classes = classes.map(String::as_str).collect::<Vec<_>>();
    let language = classes.first().copied();
    let numbered = attr.classes.iter().any(|class| class == "numberLines");
    let delimiter = if language.is_some() || numbered {
        "----"
    } else {
        "...."
    };
    if code.lines().any(|line| line == delimiter) {
        return Err(unsupported(
            format,
            "code block contains its AsciiDoc delimiter",
        ));
    }
    if language.is_some() || numbered {
        output.push_str("[source");
        if numbered {
            output.push_str("%linesnum");
        }
        for class in classes {
            output.push(',');
            output.push_str(class);
        }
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

fn write_span(
    format: &str,
    dialect: Dialect,
    attr: &folio_core::model::Attr,
    children: &[Inline],
    table_cell: bool,
    output: &mut String,
) -> Result<(), FormatError> {
    if attr.identifier.is_empty() && attr.classes.is_empty() {
        return write_inlines_with_table_context(format, dialect, children, table_cell, output);
    }
    if (!attr.identifier.is_empty() && !safe_identifier(&attr.identifier))
        || attr.classes.iter().any(|class| !safe_language(class))
    {
        return Err(unsupported(format, "unsafe span ID or class"));
    }
    output.push('[');
    if !attr.identifier.is_empty() {
        output.push('#');
        output.push_str(&attr.identifier);
    }
    for (index, class) in attr.classes.iter().enumerate() {
        if !attr.identifier.is_empty() || index > 0 {
            output.push(' ');
        }
        output.push('.');
        output.push_str(class);
    }
    output.push_str("]#");
    write_inlines_with_table_context(format, dialect, children, table_cell, output)?;
    output.push('#');
    Ok(())
}

fn write_inlines(
    format: &str,
    dialect: Dialect,
    inlines: &[Inline],
    output: &mut String,
) -> Result<(), FormatError> {
    write_inlines_with_table_context(format, dialect, inlines, false, output)
}

fn write_inlines_with_table_context(
    format: &str,
    dialect: Dialect,
    inlines: &[Inline],
    table_cell: bool,
    output: &mut String,
) -> Result<(), FormatError> {
    for inline in inlines {
        match inline {
            Inline::Str(text) => {
                write_safe_text_with_table_context(format, text, table_cell, output)?
            }
            Inline::RawInline(raw_format, _) if table_cell && raw_format == "asciidoc" => {
                return Err(unsupported(
                    format,
                    "raw AsciiDoc is unsupported in table cells",
                ));
            }
            Inline::RawInline(raw_format, content) if raw_format == "asciidoc" => {
                output.push_str(content)
            }
            Inline::RawInline(_, _) => {}
            Inline::Cite(_, visible) => {
                write_inlines_with_table_context(format, dialect, visible, table_cell, output)?
            }
            Inline::Math(MathType::InlineMath, math) => {
                write_inline_math(format, dialect, math, output)?
            }
            Inline::Space | Inline::SoftBreak => output.push(' '),
            Inline::LineBreak => output.push_str(" +\n"),
            Inline::Span(attr, children) => {
                write_span(format, dialect, attr, children, table_cell, output)?;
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
                write_inlines_with_table_context(format, dialect, children, table_cell, output)?;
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
                write_safe_text_with_table_context(format, text, table_cell, output)?;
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
                write_safe_text_with_table_context(format, text, table_cell, output)?;
                output.push(marker);
            }
            Inline::SmallCaps(children) if matches!(children.as_slice(), [Inline::Str(text)] if !text.is_empty() && !text.contains('#')) =>
            {
                output.push_str("[smallcaps]#");
                let [Inline::Str(text)] = children.as_slice() else {
                    unreachable!("guard restricts small caps to one string")
                };
                write_safe_text_with_table_context(format, text, table_cell, output)?;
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
                write_inlines_with_table_context(format, dialect, children, table_cell, output)?;
                output.push('#');
            }
            Inline::Note(blocks) => {
                if let Some(note) = simple_note_inlines(blocks) {
                    output.push_str("footnote:[");
                    write_inlines_with_table_context(format, dialect, note, table_cell, output)?;
                    output.push(']');
                } else {
                    output.push_str("[multiblock footnote omitted]");
                }
            }
            Inline::Image(attr, alt, target)
                if (attr_is_empty(attr) || image_alignment_is_ignored(attr))
                    && target.title.is_empty()
                    && safe_image_target(&target.url)
                    && !alt.is_empty() =>
            {
                output.push_str("image:");
                output.push_str(&target.url);
                output.push('[');
                write_inlines_with_table_context(format, dialect, alt, table_cell, output)?;
                output.push(']');
            }
            Inline::Link(attr, label, target)
                if attr.identifier.is_empty()
                    && attr.classes.is_empty()
                    && attr.key_values.is_empty()
                    && safe_link_target(&target.url)
                    && !label.is_empty()
                    && !label.iter().any(|item| matches!(item, Inline::Link(..))) =>
            {
                if target.url.starts_with('#') {
                    output.push_str("link:");
                }
                output.push_str(&target.url);
                output.push('[');
                write_inlines_with_table_context(format, dialect, label, table_cell, output)?;
                output.push(']');
            }
            Inline::Code(_, text) if code_is_safe(text) => {
                let delimiter = "`".repeat(longest_backtick_run(text) + 1);
                output.push_str(&delimiter);
                for ch in text.chars() {
                    if matches!(ch, '[' | ']' | '<' | '>') {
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
                output.push_str(&delimiter);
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
    write_safe_text_with_table_context(format, text, false, output)
}

fn write_safe_text_with_table_context(
    format: &str,
    text: &str,
    table_cell: bool,
    output: &mut String,
) -> Result<(), FormatError> {
    if !text.chars().all(safe_text_character) {
        return Err(unsupported(
            format,
            "text contains characters outside the verified subset",
        ));
    }
    for character in text.chars() {
        if table_cell && character == '|' {
            output.push_str("{vbar}");
        } else {
            write_literal_character(character, output);
        }
    }
    Ok(())
}

fn write_literal_character(character: char, output: &mut String) {
    if matches!(
        character,
        '[' | ']' | '*' | '_' | '\\' | '#' | '{' | '<' | '>' | '|' | '`'
    ) {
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
    ch.is_alphanumeric()
        || (!ch.is_ascii() && !ch.is_control())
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
                | '!'
                | '?'
                | '@'
                | '$'
                | '%'
                | '"'
                | '\''
                | '`'
                | '('
                | ')'
                | '{'
                | '}'
                | '<'
                | '>'
                | '='
                | '|'
        )
}

fn safe_link_target(url: &str) -> bool {
    safe_internal_target(url) || safe_https_url(url) || safe_mailto_url(url)
}

fn safe_image_target(url: &str) -> bool {
    safe_https_url(url) || {
        let path = url.strip_prefix('/').unwrap_or(url);
        !path.is_empty()
            && !url.starts_with("//")
            && path
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..")
            && url
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '/' | '.' | '-' | '_' | '~'))
    }
}

fn safe_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(host, port)| (host, Some(port)));
    valid_host(host)
        && port.is_none_or(|port| {
            !port.is_empty()
                && port.bytes().all(|byte| byte.is_ascii_digit())
                && port.parse::<u16>().is_ok()
        })
        && url.chars().all(|ch| {
            ch.is_ascii_alphanumeric()
                || matches!(
                    ch,
                    ':' | '/' | '.' | '-' | '_' | '~' | '?' | '&' | '=' | '%' | '#' | '+'
                )
        })
        && valid_percent_escapes(url)
}

fn safe_mailto_url(url: &str) -> bool {
    let Some(address) = url.strip_prefix("mailto:") else {
        return false;
    };
    let mailbox = address.split('?').next().unwrap_or_default();
    let Some((local, domain)) = mailbox.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && safe_mailto_local_part(local)
        && valid_host(domain)
        && !domain.contains('@')
        && safe_mailto_characters(address)
        && valid_percent_escapes(address)
}

fn safe_mailto_local_part(local: &str) -> bool {
    local.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-' | '+')
    })
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
}

fn safe_mailto_characters(value: &str) -> bool {
    value.chars().all(|ch| {
        ch.is_ascii_alphanumeric()
            || matches!(
                ch,
                '@' | '.' | '_' | '-' | '+' | '%' | '?' | '=' | '&' | ';' | ','
            )
    })
}

fn valid_percent_escapes(value: &str) -> bool {
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let Some(high) = bytes.next() else {
                return false;
            };
            let Some(low) = bytes.next() else {
                return false;
            };
            if !high.is_ascii_hexdigit() || !low.is_ascii_hexdigit() {
                return false;
            }
        }
    }
    true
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

fn image_alignment_is_ignored(attr: &folio_core::model::Attr) -> bool {
    attr.identifier.is_empty()
        && attr.key_values.is_empty()
        && attr.classes.as_slice() == ["align-center"]
}

fn longest_backtick_run(text: &str) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for character in text.chars() {
        if character == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

fn code_is_safe(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|character| matches!(character, '\n' | '`') || safe_text_character(character))
}

fn unsupported(format: &str, reason: &str) -> FormatError {
    FormatError::new(format, reason)
}
