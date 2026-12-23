//! Non-executing LaTeX reader for Folioforge's document model.
//!
//! The source is lexed once, macros are expanded as tokens are read, and
//! constructs are tried in turn with backtracking. Quotas bound nesting, macro
//! expansion and the total number of steps.
mod accents;
mod blocks;
mod builder;
mod citations;
mod date;
mod finish;
mod inlines;
mod input;
mod macros;
mod math;
mod media;
mod names;
mod parser;
mod tables;
mod tokens;
mod units;

use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tiki::identifiers::IdentifierOptions;
use folio_core::model::{Block, DiagnosticCode, Document, MediaStore, MetaValue};
use folio_core::resource::{ConversionContext, ResolvedResource};
use parser::{Miss, Parser};
use std::collections::BTreeMap;

const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
const MAX_NESTING: usize = 512;
const MAX_INCLUDES: usize = 100;
/// The nesting quota needs well under this even in unoptimized builds.
const PARSER_STACK_BYTES: usize = 128 * 1024 * 1024;
const EXTENSIONS: &[&str] = &[
    "ascii_identifiers",
    "auto_identifiers",
    "east_asian_line_breaks",
    "empty_paragraphs",
    "gfm_auto_identifiers",
    "latex_macros",
    "literate_haskell",
    "raw_tex",
    "smart",
    "task_lists",
];

pub struct LatexReader;

impl Reader for LatexReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let text = decode(source)?;
        let mut extensions = Extensions::default();
        let mut joins_wide_lines = false;
        for item in &options.extensions {
            match item.name.as_str() {
                "raw_tex" => extensions.raw_tex = item.enabled,
                "latex_macros" => extensions.macros = item.enabled,
                "smart" => extensions.smart = item.enabled,
                "auto_identifiers" => extensions.identifiers.auto = item.enabled,
                "gfm_auto_identifiers" => extensions.identifiers.gfm = item.enabled,
                "ascii_identifiers" => extensions.identifiers.ascii = item.enabled,
                "literate_haskell" => extensions.literate_haskell = item.enabled,
                "east_asian_line_breaks" => joins_wide_lines = item.enabled,
                // The reference reads LaTeX alike with and without these.
                "empty_paragraphs" | "task_lists" => {}
                name => return Err(error(format!("unknown extension {name:?}"))),
            }
        }
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(error("tab stop must be greater than zero"));
        }
        let text = normalize_tabs(text, tab_stop, options.preserve_tabs)?;
        let (metadata, mut blocks) = parse_on_dedicated_stack(text, extensions, context)?;
        crate::walk::add_image_extension(&mut blocks, &options.reading.default_image_extension);
        let mut media = MediaStore::with_limit(128 * 1024 * 1024);
        let mut media_references = Vec::new();
        media::resolve(&mut blocks, context, &mut media, &mut media_references)?;
        let mut document = Document {
            api_version: vec![1, 23, 1, 2],
            metadata,
            blocks,
            media,
            media_references,
            ..Document::empty()
        };
        if joins_wide_lines {
            crate::common::east_asian::remove_soft_breaks(&mut document);
        }
        if let Some(diagnostic) = context.validate_document(&document).into_iter().next() {
            return Err(error(diagnostic.to_string()));
        }
        Ok(document)
    }
}

fn decode(source: &[u8]) -> Result<&str, FormatError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(error(format!(
            "input exceeds the {MAX_SOURCE_BYTES} byte limit"
        )));
    }
    let text =
        std::str::from_utf8(source).map_err(|e| error(format!("input is not valid UTF-8: {e}")))?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(text))
}

fn error(message: impl Into<String>) -> FormatError {
    FormatError::new("latex", message)
}

type Parsed = (BTreeMap<String, MetaValue>, Vec<Block>);

/// Parse on a thread with a known stack, so that the nesting quota holds
/// whatever stack the caller has.
fn parse_on_dedicated_stack(
    text: String,
    extensions: Extensions,
    context: &mut ConversionContext,
) -> Result<Parsed, FormatError> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("latex-reader".into())
            .stack_size(PARSER_STACK_BYTES)
            .spawn_scoped(scope, || parse(text, extensions, context))
            .map_err(|e| error(format!("cannot start the parser thread: {e}")))?
            .join()
            .map_err(|_| error("internal error: the parser thread panicked"))?
    })
}

fn parse(
    text: String,
    extensions: Extensions,
    context: &mut ConversionContext,
) -> Result<Parsed, FormatError> {
    let mut parser = Parser::new(
        text,
        extensions,
        Box::new(|path, report| include(path, report, context)),
    );
    let blocks = parser.blocks();
    let complete = blocks.is_ok() && matches!(parser.peek(), Ok(None));
    match blocks {
        Ok(mut blocks) if complete => {
            let metadata = parser.finish(&mut blocks, extensions.identifiers);
            Ok((metadata, blocks))
        }
        Err(Miss::Fatal(failure)) => Err(failure),
        _ => Err(parser.failure()),
    }
}

/// The text of a file included by the document, if a granted root holds it.
fn include(path: &str, report: bool, context: &mut ConversionContext) -> Option<String> {
    let resolved = context.resolve(path);
    if let Ok(ResolvedResource::Embedded { asset, .. }) = &resolved
        && let Ok(text) = decode(&asset.bytes)
        && let Ok(text) = normalize_tabs(text, 4, false)
    {
        return Some(text);
    }
    if report {
        context.warn(
            DiagnosticCode::ResourceNotFound,
            format!("could not load include file {path}"),
            resolved.err().map(|diagnostic| diagnostic.to_string()),
        );
    }
    None
}

fn normalize_tabs(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<String, FormatError> {
    let mut normalized = String::with_capacity(source.len());
    let mut column = 0usize;
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            normalized.push('\n');
            column = 0;
        } else if ch == '\n' {
            normalized.push(ch);
            column = 0;
        } else if ch == '\t' && !preserve_tabs {
            let spaces = tab_stop - column % tab_stop;
            if normalized.len().saturating_add(spaces) > MAX_SOURCE_BYTES {
                return Err(error(format!(
                    "tab-expanded input exceeds the {MAX_SOURCE_BYTES} byte limit"
                )));
            }
            normalized.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
        } else {
            if normalized.len().saturating_add(ch.len_utf8()) > MAX_SOURCE_BYTES {
                return Err(error(format!(
                    "normalized input exceeds the {MAX_SOURCE_BYTES} byte limit"
                )));
            }
            normalized.push(ch);
            column += 1;
        }
    }
    Ok(normalized)
}

#[derive(Clone, Copy)]
struct Extensions {
    raw_tex: bool,
    macros: bool,
    smart: bool,
    literate_haskell: bool,
    identifiers: IdentifierOptions,
}

impl Default for Extensions {
    fn default() -> Self {
        Self {
            raw_tex: false,
            macros: true,
            smart: true,
            literate_haskell: false,
            identifiers: IdentifierOptions {
                auto: true,
                gfm: false,
                ascii: false,
            },
        }
    }
}
