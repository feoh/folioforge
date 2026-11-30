//! Unregistered, deliberately narrow candidate for Pandoc's `native` writer.
//!
//! This implements only constructor forms checked byte-for-byte against the
//! pinned Pandoc 3.14 oracle. Root block-list wrapping is supported when every
//! item fits on one line; other pretty-printer layouts fail explicitly.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Attr, Block, Document, Inline};
use folio_core::resource::ConversionContext;

const LINE_WIDTH: usize = 80;
const RIBBON_WIDTH: usize = 60;

pub struct NativeWriter;

impl Writer for NativeWriter {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut blocks = Vec::with_capacity(document.blocks.len());
        for block in &document.blocks {
            blocks.push(format_block(block)?);
        }

        let compact = if blocks.is_empty() {
            "[]".to_owned()
        } else {
            format!("[ {} ]", blocks.join(" , "))
        };
        let output = if compact.len() <= LINE_WIDTH {
            format!("{compact}\n")
        } else {
            if blocks.iter().any(|block| block.len() + 2 > RIBBON_WIDTH) {
                return Err(unsupported(
                    "a wrapped block-list item exceeds the verified one-line layout",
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
        Block::BulletList(items) => {
            let items = items
                .iter()
                .map(|item| format_block_list(item))
                .collect::<Result<Vec<_>, _>>()?;
            format!("BulletList {}", format_list(&items))
        }
        Block::CodeBlock(attr, code) => {
            format!("CodeBlock {} {}", format_attr(attr)?, quoted(code, true)?)
        }
        Block::HorizontalRule => "HorizontalRule".to_owned(),
        _ => {
            return Err(unsupported(
                "block constructor is outside the verified subset",
            ));
        }
    };
    if rendered.len() > RIBBON_WIDTH {
        return Err(unsupported(
            "block constructor exceeds the verified one-line pretty-print layout",
        ));
    }
    Ok(rendered)
}

fn format_block_list(blocks: &[Block]) -> Result<String, FormatError> {
    let blocks = blocks
        .iter()
        .map(format_block)
        .collect::<Result<Vec<_>, _>>()?;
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
    let mut output = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' if allow_newline => output.push_str("\\n"),
            character if character.is_ascii_graphic() || character == ' ' => output.push(character),
            _ => {
                return Err(unsupported(
                    "string contains a character outside the verified quoting subset",
                ));
            }
        }
    }
    output.push('"');
    Ok(output)
}

fn unsupported(message: &str) -> FormatError {
    FormatError::new("native", message)
}
