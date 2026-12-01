//! Unregistered, deliberately narrow candidate for Pandoc's `native` writer.
//!
//! This implements only constructor forms checked byte-for-byte against the
//! pinned Pandoc 3.14 oracle. Root block-list wrapping is supported when every
//! item fits on one line; other pretty-printer layouts fail explicitly.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Attr, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, MetaValue,
};
use folio_core::resource::ConversionContext;

const RIBBON_WIDTH: usize = 60;

pub struct NativeWriter;

impl Writer for NativeWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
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
    if document.metadata.is_empty() && document.blocks.is_empty() {
        return Ok("Pandoc Meta { unMeta = fromList [] } []\n".to_owned());
    }
    if document.metadata.len() != 1 || document.blocks.len() > 1 {
        return Err(unsupported(
            "standalone native output is supported only for an empty document or the pinned title/paragraph shape",
        ));
    }
    let title = match document.metadata.get("title") {
        Some(MetaValue::String(title)) => format!("MetaString {}", quoted(title, false)?),
        Some(MetaValue::Inlines(inlines)) if matches!(inlines.as_slice(), [Inline::Str(_)]) => {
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
    let output = if title.starts_with("MetaInlines ") {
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

fn format_block(block: &Block) -> Result<String, FormatError> {
    let rendered = match block {
        Block::Plain(inlines) => format!("Plain {}", format_inlines(inlines)?),
        Block::Para(inlines) => format!("Para {}", format_inlines(inlines)?),
        Block::Header(level, attr, inlines) => format!(
            "Header {level} {} {}",
            format_attr(attr)?,
            format_inlines(inlines)?
        ),
        Block::BlockQuote(blocks) => format!("BlockQuote {}", format_block_list(blocks)?),
        Block::Div(attr, blocks) => {
            format!("Div {} {}", format_attr(attr)?, format_block_list(blocks)?)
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
        Block::HorizontalRule => "HorizontalRule".to_owned(),
        _ => {
            return Err(unsupported(
                "block constructor is outside the verified subset",
            ));
        }
    };
    if rendered.contains('\n') {
        if rendered.lines().any(|line| line.len() > RIBBON_WIDTH) {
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
    block.lines().all(|line| line.len() + 2 <= RIBBON_WIDTH)
}

fn format_bullet_list(items: &[Vec<Block>]) -> Result<String, FormatError> {
    if items.is_empty() || items.len() > 2 {
        return Err(unsupported(
            "bullet lists are supported only with one or two pinned plain-text items",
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
    } else {
        format!("BulletList\n    {item_list}")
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
        || items.len() > 2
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
    let rendered = if items.len() == 1 {
        format!(
            "OrderedList\n    ( {} , {style} , {delimiter} ) {item_list}",
            attributes.start
        )
    } else {
        format!(
            "OrderedList\n    ( {} , {style} , {delimiter} )\n    {item_list}",
            attributes.start
        )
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
