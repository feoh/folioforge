//! Reader for roff manual pages (`man`).
//!
//! Reading interprets man macros, inline escapes, and the data-defining roff
//! requests (`.de`, `.ds`, constant `.if`/`.ie`/`.el` conditions). `.so`
//! includes a file that the conversion may read. No program is run and no other
//! troff request is evaluated; unknown requests are skipped like the reference reader does.
mod compose;
mod glyphs;
mod includes;
mod inlines;
mod lexer;
mod man;
mod tbl;
mod unicode;
pub(crate) mod writer;

use lexer::Finding;
pub(crate) use lexer::resolve_glyph;

use crate::extensions::Extensions;
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::source_place::{SourceName, missing_include};
use crate::tiki::{IdentifierOptions, IdentifierRegistry};
use folio_core::model::{Attr, Block, Document};
use folio_core::resource::ConversionContext;

pub struct ManReader;

impl Reader for ManReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let identifiers = Extensions::of_reader("man", options)?.identifiers();
        read_man(source, identifiers, context)
    }
}

/// Read man source. Invalid UTF-8 is decoded as Latin-1, as the reference
/// reader does; a byte-order mark and carriage returns are dropped.
fn read_man(
    source: &[u8],
    identifiers: IdentifierOptions,
    context: &mut ConversionContext,
) -> Result<Document, FormatError> {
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
    let notes_skipped = context.wants_information();
    let lexed = lexer::tokenize(&text, notes_skipped, context).map_err(|error| {
        FormatError::new(
            "man",
            format!(
                "line {}, column {}: {}",
                error.line, error.column, error.message
            ),
        )
    })?;
    let name = SourceName::of_input(context);
    let (findings, indexes): (Vec<_>, Vec<_>) = lexed.findings.into_iter().unzip();
    let places = lexed.source.places(&indexes);
    for (finding, (line, column)) in findings.into_iter().zip(places) {
        match finding {
            Finding::Missing(path) => {
                let place = name.place(line, column);
                context.warn_of_mistake(missing_include(&path, &place));
            }
            Finding::Skipped { markup, replaced } => {
                let (line, column) = replaced.after((line, column));
                context.record_skipped(&markup, &name.place(line, column));
            }
        }
    }
    let parsed = man::parse(&lexed.tokens, notes_skipped)
        .map_err(|message| FormatError::new("man", message))?;
    let (requests, indexes): (Vec<_>, Vec<_>) = parsed.skipped.into_iter().unzip();
    for (request, (line, column)) in requests.iter().zip(lexed.source.places(&indexes)) {
        context.record_skipped(request, &name.place(line, column));
    }
    let mut blocks = parsed.blocks;
    if identifiers.auto {
        assign_identifiers(&mut blocks, identifiers, &mut IdentifierRegistry::default());
    }
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        metadata: parsed.metadata,
        blocks,
        ..Document::empty()
    })
}

fn assign_identifiers(
    blocks: &mut [Block],
    options: IdentifierOptions,
    used: &mut IdentifierRegistry,
) {
    for block in blocks {
        match block {
            Block::Header(_, attr, inlines) => {
                *attr = Attr {
                    identifier: used.register(options, inlines),
                    ..Attr::empty()
                };
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => {
                assign_identifiers(inner, options, used)
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    assign_identifiers(item, options, used);
                }
            }
            Block::DefinitionList(items) => {
                for (_, definitions) in items {
                    for definition in definitions {
                        assign_identifiers(definition, options, used);
                    }
                }
            }
            _ => {}
        }
    }
}
