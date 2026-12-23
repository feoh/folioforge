//! Reader for roff manual pages (`man`).
//!
//! Reading interprets man macros, inline escapes, and the data-defining roff
//! requests (`.de`, `.ds`, constant `.if`/`.ie`/`.el` conditions). It never
//! opens included files (`.so`), runs programs, or evaluates other troff
//! requests; unknown requests are skipped like the reference reader does.
mod compose;
mod glyphs;
mod inlines;
mod lexer;
mod man;
mod tbl;
mod unicode;
pub(crate) mod writer;

use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Attr, Block, Document, Inline};
use folio_core::resource::ConversionContext;
use std::collections::HashSet;

pub struct ManReader;

impl Reader for ManReader {
    /// `east_asian_line_breaks` is accepted as a no-op: the man reader joins
    /// source lines with `Space`, never `SoftBreak`, so the extension has no
    /// input to act on.
    fn supports_extension(&self, name: &str) -> bool {
        matches!(name, "auto_identifiers" | "east_asian_line_breaks")
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let mut auto_identifiers = true;
        for extension in &options.extensions {
            if extension.name == "auto_identifiers" {
                auto_identifiers = extension.enabled;
            }
        }
        read_man(source, auto_identifiers)
    }
}

/// Read man source. Invalid UTF-8 is decoded as Latin-1, as the reference
/// reader does; a byte-order mark and carriage returns are dropped.
pub fn read_man(source: &[u8], auto_identifiers: bool) -> Result<Document, FormatError> {
    let decoded = match std::str::from_utf8(source) {
        Ok(text) => text.to_owned(),
        Err(_) => source.iter().map(|byte| char::from(*byte)).collect(),
    };
    let text: String = decoded
        .strip_prefix('\u{FEFF}')
        .unwrap_or(&decoded)
        .chars()
        .filter(|character| *character != '\r')
        .collect();
    let tokens = lexer::tokenize(&text).map_err(|error| {
        FormatError::new(
            "man",
            format!(
                "line {}, column {}: {}",
                error.line, error.column, error.message
            ),
        )
    })?;
    let parsed = man::parse(&tokens).map_err(|message| FormatError::new("man", message))?;
    let mut blocks = parsed.blocks;
    if auto_identifiers {
        assign_identifiers(&mut blocks, &mut HashSet::new());
    }
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        metadata: parsed.metadata,
        blocks,
        ..Document::empty()
    })
}

/// Give every header a unique identifier in document order, using Pandoc's
/// default `auto_identifiers` scheme.
fn assign_identifiers(blocks: &mut [Block], used: &mut HashSet<String>) {
    for block in blocks {
        match block {
            Block::Header(_, attr, inlines) => {
                let base = identifier_base(inlines);
                let mut identifier = base.clone();
                let mut suffix = 1;
                while used.contains(&identifier) {
                    identifier = format!("{base}-{suffix}");
                    suffix += 1;
                }
                used.insert(identifier.clone());
                *attr = Attr {
                    identifier,
                    ..Attr::empty()
                };
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => assign_identifiers(inner, used),
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    assign_identifiers(item, used);
                }
            }
            Block::DefinitionList(items) => {
                for (_, definitions) in items {
                    for definition in definitions {
                        assign_identifiers(definition, used);
                    }
                }
            }
            _ => {}
        }
    }
}

fn identifier_base(inlines: &[Inline]) -> String {
    let lowered = inlines::stringify(inlines).to_lowercase();
    let filtered: String = lowered
        .chars()
        .filter(|c| {
            haskell_is_space(*c) || unicode::is_alpha_num(*c) || matches!(c, '_' | '-' | '.')
        })
        .collect();
    let joined = filtered
        .split(haskell_is_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let identifier = joined.trim_start_matches(|c: char| !unicode::is_alpha(c));
    if identifier.is_empty() {
        "section".to_owned()
    } else {
        identifier.to_owned()
    }
}

/// Haskell's `Data.Char.isSpace`: ASCII whitespace, no-break space, and the
/// Unicode space separators (but not line/paragraph separators).
fn haskell_is_space(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t'..='\r'
            | '\u{A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
    )
}
