//! Reader for TikiWiki markup, matching Pandoc 3.14's `tikiwiki` reader.
//!
//! Block and inline rules live in [`dialect`]; this module owns input
//! normalization, reader extensions and the document-level passes.
mod builder;
mod categories;
mod dialect;
pub(crate) mod identifiers;
mod nfd_ascii;

use crate::registry::{FormatError, FormatOptions, Reader};
pub(crate) use builder::Inlines;
use folio_core::model::{Block, Document, Inline};
use folio_core::resource::ConversionContext;
pub(crate) use identifiers::{IdentifierOptions, IdentifierRegistry, inline_list_to_identifier};
use unicode_width::UnicodeWidthChar;

/// Reader extensions Pandoc 3.14 accepts for `tikiwiki`.
pub const EXTENSIONS: &[&str] = &[
    "ascii_identifiers",
    "auto_identifiers",
    "east_asian_line_breaks",
    "gfm_auto_identifiers",
];

/// Pandoc expands tabs to this stop before handing text to the reader.
const TAB_STOP: usize = 4;

pub struct TikiWikiReader;

impl Reader for TikiWikiReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let text = std::str::from_utf8(source).map_err(|error| {
            FormatError::new("tikiwiki", format!("input is not UTF-8: {error}"))
        })?;
        read_with_options(text, options)
    }
}

#[derive(Clone, Copy, Debug)]
struct TikiOptions {
    identifiers: IdentifierOptions,
    east_asian_line_breaks: bool,
    tab_stop: usize,
    preserve_tabs: bool,
}

impl TikiOptions {
    fn from_format(options: &FormatOptions) -> Result<Self, FormatError> {
        let tab_stop = options.tab_stop.unwrap_or(TAB_STOP);
        if tab_stop == 0 {
            return Err(FormatError::new(
                "tikiwiki",
                "tab stop must be greater than zero",
            ));
        }
        let mut resolved = Self {
            identifiers: IdentifierOptions {
                auto: true,
                gfm: false,
                ascii: false,
            },
            east_asian_line_breaks: false,
            tab_stop,
            preserve_tabs: options.preserve_tabs,
        };
        for extension in &options.extensions {
            let enabled = extension.enabled;
            match extension.name.as_str() {
                "auto_identifiers" => resolved.identifiers.auto = enabled,
                "gfm_auto_identifiers" => resolved.identifiers.gfm = enabled,
                "ascii_identifiers" => resolved.identifiers.ascii = enabled,
                "east_asian_line_breaks" => resolved.east_asian_line_breaks = enabled,
                other => {
                    return Err(FormatError::new(
                        "tikiwiki",
                        format!("unknown extension {other:?}"),
                    ));
                }
            }
        }
        Ok(resolved)
    }
}

/// Reads TikiWiki text with Pandoc's default `tikiwiki` extensions.
pub fn read(source: &str) -> Result<Document, FormatError> {
    read_with_options(source, &FormatOptions::default())
}

fn read_with_options(source: &str, options: &FormatOptions) -> Result<Document, FormatError> {
    let options = TikiOptions::from_format(options)?;
    let normalized = normalize_input(source, options.tab_stop, options.preserve_tabs)?;
    let mut blocks = dialect::parse(&normalized, options.identifiers).map_err(|failure| {
        FormatError::new(
            "tikiwiki",
            match failure {
                dialect::ParseFailure::Syntax { line, column } => {
                    format!("parse error at line {line}, column {column}")
                }
                dialect::ParseFailure::InvalidCharacterEscape(value) => format!(
                    "character escape ~{value}~ is not a Unicode code point (Prelude.chr: bad argument: {value})"
                ),
                dialect::ParseFailure::TooDeep => {
                    "inline markup is nested too deeply to read".to_owned()
                }
            },
        )
    })?;
    if options.east_asian_line_breaks {
        walk_inline_lists(&mut blocks, &mut remove_east_asian_soft_breaks);
    }
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        blocks,
        ..Document::empty()
    })
}

/// Pandoc's input preparation for this reader: drop a byte-order mark and
/// carriage returns, expand tabs, end every line with a newline, then
/// guarantee two trailing newlines (`ensureFinalNewlines 2`).
fn normalize_input(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<String, FormatError> {
    const MAX_NORMALIZED_SOURCE_BYTES: usize = 128 * 1024 * 1024;
    if tab_stop == 0 {
        return Err(FormatError::new(
            "tikiwiki",
            "tab stop must be greater than zero",
        ));
    }
    if source.len() > MAX_NORMALIZED_SOURCE_BYTES {
        return Err(FormatError::new(
            "tikiwiki",
            "input exceeds the 128 MiB reader limit",
        ));
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut out = String::with_capacity(
        source
            .len()
            .saturating_add(2)
            .min(MAX_NORMALIZED_SOURCE_BYTES),
    );
    for line in source.split_terminator('\n') {
        let mut column = 0;
        for ch in line.chars().filter(|ch| *ch != '\r') {
            if ch == '\t' && !preserve_tabs {
                let width = tab_stop - column % tab_stop;
                if out.len().saturating_add(width).saturating_add(2) > MAX_NORMALIZED_SOURCE_BYTES {
                    return Err(FormatError::new(
                        "tikiwiki",
                        "expanded source exceeds the 128 MiB reader limit",
                    ));
                }
                out.extend(std::iter::repeat_n(' ', width));
                column = column.saturating_add(width);
            } else {
                if out.len().saturating_add(ch.len_utf8()).saturating_add(2)
                    > MAX_NORMALIZED_SOURCE_BYTES
                {
                    return Err(FormatError::new(
                        "tikiwiki",
                        "normalized source exceeds the 128 MiB reader limit",
                    ));
                }
                out.push(ch);
                if ch == '\n' {
                    column = 0;
                } else {
                    column = column.saturating_add(1);
                }
            }
        }
        if out.len() == MAX_NORMALIZED_SOURCE_BYTES {
            return Err(FormatError::new(
                "tikiwiki",
                "normalized source exceeds the 128 MiB reader limit",
            ));
        }
        out.push('\n');
    }
    let trailing = out.chars().rev().take_while(|ch| *ch == '\n').count();
    for _ in trailing..2 {
        if out.len() == MAX_NORMALIZED_SOURCE_BYTES {
            return Err(FormatError::new(
                "tikiwiki",
                "normalized source exceeds the 128 MiB reader limit",
            ));
        }
        out.push('\n');
    }
    Ok(out)
}

fn walk_inline_lists(blocks: &mut [Block], visit: &mut impl FnMut(&mut Vec<Inline>)) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                walk_inlines(inlines, visit)
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    walk_inline_lists(item, visit);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    walk_inlines(term, visit);
                    for definition in definitions {
                        walk_inline_lists(definition, visit);
                    }
                }
            }
            Block::Table(table) => {
                for row in table.head.rows.iter_mut().chain(
                    table
                        .bodies
                        .iter_mut()
                        .flat_map(|body| body.body_rows.iter_mut()),
                ) {
                    for cell in &mut row.cells {
                        walk_inline_lists(&mut cell.blocks, visit);
                    }
                }
            }
            _ => {}
        }
    }
}

fn walk_inlines(inlines: &mut Vec<Inline>, visit: &mut impl FnMut(&mut Vec<Inline>)) {
    for inline in inlines.iter_mut() {
        match inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _) => walk_inlines(children, visit),
            _ => {}
        }
    }
    visit(inlines);
}

/// Pandoc's `eastAsianLineBreakFilter`: drop a soft break between two
/// wide characters.
fn remove_east_asian_soft_breaks(inlines: &mut Vec<Inline>) {
    let mut index = inlines.len();
    while index > 0 {
        index -= 1;
        if index + 2 < inlines.len()
            && inlines[index + 1] == Inline::SoftBreak
            && last_char(&inlines[index]).is_some_and(is_wide)
            && first_char(&inlines[index + 2]).is_some_and(is_wide)
        {
            inlines.remove(index + 1);
        }
    }
}

fn is_wide(ch: char) -> bool {
    ch.width() == Some(2)
}

fn inline_text(inline: &Inline) -> String {
    match inline {
        Inline::Str(text) | Inline::Code(_, text) => text.clone(),
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => " ".to_owned(),
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _) => children.iter().map(inline_text).collect(),
        _ => String::new(),
    }
}

fn last_char(inline: &Inline) -> Option<char> {
    inline_text(inline).chars().next_back()
}

fn first_char(inline: &Inline) -> Option<char> {
    inline_text(inline).chars().next()
}
