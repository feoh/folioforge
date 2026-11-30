//! Unregistered, deliberately narrow candidate for Pandoc's `native` writer.
//!
//! This implements only constructor forms checked byte-for-byte against the
//! pinned Pandoc 3.14 oracle. Root block-list wrapping is supported when every
//! item fits on one line; other pretty-printer layouts fail explicitly.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Attr, Block, Document, Inline};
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
            return Err(unsupported(
                "standalone native output with metadata is outside the verified subset",
            ));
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
        Block::Div(attr, blocks) => {
            format!("Div {} {}", format_attr(attr)?, format_block_list(blocks)?)
        }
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
