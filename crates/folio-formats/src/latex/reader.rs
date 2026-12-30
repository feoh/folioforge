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
use crate::repetition;
use crate::source_place::SourceName;
use crate::tiki::identifiers::IdentifierOptions;
use folio_core::model::{Block, Document, MediaStore, MetaValue};
use folio_core::resource::ConversionContext;
use parser::{Finding, Miss, Parser};
use std::collections::BTreeMap;
use std::path::Path;

const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
const MAX_NESTING: usize = 512;
const MAX_INCLUDES: usize = 100;
/// The nesting quota needs well under this even in unoptimized builds.
const PARSER_STACK_BYTES: usize = 128 * 1024 * 1024;

/// Whether a command stands for text by itself, and so takes no argument.
pub(crate) fn is_symbol(name: &str) -> bool {
    names::symbol(name).is_some()
}

pub(crate) fn is_quantity(name: &str) -> bool {
    units::is_quantity(name)
}

/// What a `siunitx` unit or prefix macro prints.
pub(crate) fn unit_symbol(name: &str) -> Option<&'static str> {
    units::unit_symbol(name).or_else(|| units::prefix(name))
}

/// The letter and the index of a physical constant that serves as a unit.
pub(crate) fn unit_constant(name: &str) -> Option<(&'static str, &'static str)> {
    units::constant(name)
}

pub(crate) fn is_math_environment(name: &str) -> bool {
    math::is_math_environment(name)
}

pub(crate) fn math_environment(name: &str, contents: &str) -> Option<folio_core::model::Inline> {
    let source = format!("\\begin{{{name}}}{contents}\\end{{{name}}}");
    let mut parser = Parser::new(source, Extensions::default(), Box::new(|_| None));
    parser.math_environment().ok().flatten()
}

pub(crate) fn quantity_inlines(
    name: &str,
    arguments: &str,
) -> Option<Vec<folio_core::model::Inline>> {
    if !units::is_quantity(name) {
        return None;
    }
    let source = format!("\\{name}{arguments}");
    let mut parser = Parser::new(source, Extensions::default(), Box::new(|_| None));
    parser.quantity(name).ok().flatten()
}

pub struct LatexReader;

impl Reader for LatexReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let text = decode(source)?;
        let known = crate::extensions::Extensions::of_reader("latex", options)?;
        let extensions = Extensions {
            raw_tex: known.has("raw_tex"),
            macros: known.has("latex_macros"),
            smart: known.has("smart"),
            literate_haskell: known.has("literate_haskell"),
            identifiers: known.identifiers(),
        };
        let joins_wide_lines = known.has("east_asian_line_breaks");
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
    let budgets = repetition::Budgets::current();
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("latex-reader".into())
            .stack_size(PARSER_STACK_BYTES)
            .spawn_scoped(scope, || parse(&text, extensions, &budgets, context))
            .map_err(|e| error(format!("cannot start the parser thread: {e}")))?
            .join()
            .map_err(|_| error("internal error: the parser thread panicked"))?
    })
}

/// For Pandoc `\bgroup` is the same as `{`, and `\egroup` as `}`. Where that
/// leaves something that cannot be read, such as `{a \egroup b}`, the text is
/// read again with each mark for itself, so that none of it is lost. If that
/// does not help, a mark without a partner takes the groups after it with it, as
/// in Pandoc, so that at least the text around them can be read.
fn parse(
    text: &str,
    extensions: Extensions,
    budgets: &repetition::Budgets,
    context: &mut ConversionContext,
) -> Result<Parsed, FormatError> {
    let mut read = |mixes, take_groups| {
        let text = text.to_owned();
        budgets
            .clone()
            .within(|| read_once(text, extensions, Marks { mixes, take_groups }, context))
    };
    let mut reading = read(true, false);
    if reading.met_marks && !reading.is_complete() {
        let other = read(false, false);
        if reading.result.is_err() || other.is_complete() {
            reading = other;
        }
    }
    for mixes in [true, false] {
        if !reading.met_marks || reading.is_complete() {
            break;
        }
        let other = read(mixes, true);
        if other.result.is_ok() && (reading.result.is_err() || other.left_out < reading.left_out) {
            reading = other;
        }
    }
    for finding in reading.findings {
        match finding {
            Finding::Warning(warning) => context.warn_of_mistake(warning),
            Finding::Information(message) => context.inform(message),
            Finding::Skipped(markup, place) => context.record_skipped(&markup, &place),
        }
    }
    reading.result
}

/// How `\bgroup` and `\egroup` are read.
#[derive(Clone, Copy)]
struct Marks {
    /// Whether they are the same as braces.
    mixes: bool,
    /// Whether one without a partner is a command with arguments.
    take_groups: bool,
}

struct Reading {
    result: Result<Parsed, FormatError>,
    findings: Vec<Finding>,
    met_marks: bool,
    /// How much text is in environments that cannot be read.
    left_out: usize,
}

impl Reading {
    fn is_complete(&self) -> bool {
        self.result.is_ok() && self.left_out == 0
    }
}

fn read_once(
    text: String,
    extensions: Extensions,
    marks: Marks,
    context: &mut ConversionContext,
) -> Reading {
    let input = SourceName::of_input(context);
    let wants_information = context.wants_information();
    let mut parser = Parser::new(text, extensions, Box::new(|path| include(path, context)));
    parser.notes_skipped = wants_information;
    parser.mixes_marks = marks.mixes;
    parser.marks_take_groups = marks.take_groups;
    let blocks = parser.blocks();
    let complete = blocks.is_ok() && matches!(parser.peek(), Ok(None));
    let result = match blocks {
        Ok(mut blocks) if complete => {
            let metadata = parser.finish(&mut blocks, extensions.identifiers);
            Ok((metadata, blocks))
        }
        Err(Miss::Fatal(failure)) => Err(failure),
        _ => Err(parser.failure()),
    };
    Reading {
        result,
        findings: parser.findings(&input),
        met_marks: parser.met_marks,
        left_out: parser.left_out.values().sum(),
    }
}

/// The text of a file included by the document, if a granted root holds it.
fn include(path: &str, context: &mut ConversionContext) -> Option<String> {
    let base = context.resource_base().to_owned();
    let (file, bytes) = context.read_source_file(&base, Path::new(path)).ok()?;
    let text = normalize_tabs(decode(&bytes).ok()?, 4, false).ok()?;
    repetition::may_include(&file, &text).then_some(text)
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
