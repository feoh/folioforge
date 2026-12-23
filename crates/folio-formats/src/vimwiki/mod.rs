//! Vimwiki reader.
//!
//! Input is normalized the way Pandoc 3.14 prepares text sources (UTF-8 with
//! Latin-1 fallback, byte-order mark and carriage returns removed, tabs
//! expanded to a tab stop of 4, final newline ensured), then parsed by the
//! dialect rules in [`dialect`]. Supported features, extension behavior and
//! known limitations are documented in `docs/vimwiki-reader.md`.

mod dialect;
mod inlines;
mod uri;

use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Block, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;

/// Extensions Pandoc 3.14 accepts for `vimwiki` input.
const MAX_NORMALIZED_SOURCE_BYTES: usize = 128 * 1024 * 1024;

pub const EXTENSIONS: &[&str] = &[
    "ascii_identifiers",
    "auto_identifiers",
    "east_asian_line_breaks",
    "gfm_auto_identifiers",
];

/// Extension switches that change vimwiki reader output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VimwikiOptions {
    /// Tab width for reader normalization.
    pub tab_stop: usize,
    /// Preserve literal input tabs instead of expanding them.
    pub preserve_tabs: bool,
    /// Generate `section`, `section-1`, … for headers whose text is empty.
    pub auto_identifiers: bool,
    /// Drop soft breaks between two East Asian wide characters.
    pub east_asian_line_breaks: bool,
}

impl Default for VimwikiOptions {
    fn default() -> Self {
        Self {
            tab_stop: 4,
            preserve_tabs: false,
            auto_identifiers: true,
            east_asian_line_breaks: false,
        }
    }
}

impl VimwikiOptions {
    /// Apply ordered `+ext`/`-ext` overrides to the vimwiki defaults.
    /// `ascii_identifiers` and `gfm_auto_identifiers` are accepted but cannot
    /// change output: generated identifiers only arise for empty header text.
    pub fn from_format_options(options: &FormatOptions) -> Self {
        let mut resolved = Self::default();
        for extension in &options.extensions {
            match extension.name.as_str() {
                "auto_identifiers" => resolved.auto_identifiers = extension.enabled,
                "east_asian_line_breaks" => resolved.east_asian_line_breaks = extension.enabled,
                _ => {}
            }
        }
        resolved
    }
}

pub struct VimwikiReader;

impl Reader for VimwikiReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let text = decode(source);
        let mut resolved = VimwikiOptions::from_format_options(options);
        resolved.tab_stop = options.tab_stop.unwrap_or(4);
        resolved.preserve_tabs = options.preserve_tabs;
        read_with_options(&text, resolved).map_err(|message| FormatError::new("vimwiki", message))
    }
}

/// Decode UTF-8, falling back to Latin-1 as Pandoc does for invalid input.
fn decode(source: &[u8]) -> String {
    match std::str::from_utf8(source) {
        Ok(text) => text.to_owned(),
        Err(_) => source.iter().map(|byte| char::from(*byte)).collect(),
    }
}

/// Read vimwiki text with the default extensions.
pub fn read(input: &str) -> Result<Document, String> {
    read_with_options(input, VimwikiOptions::default())
}

/// Read vimwiki text with explicit extension switches.
pub fn read_with_options(input: &str, options: VimwikiOptions) -> Result<Document, String> {
    if input.len() > MAX_NORMALIZED_SOURCE_BYTES {
        return Err("source exceeds the 128 MiB reader limit".to_owned());
    }
    if options.tab_stop == 0 {
        return Err("tab stop must be greater than zero".to_owned());
    }
    let source = normalize(input, options.tab_stop, options.preserve_tabs)?;
    let parsed = dialect::Parser::new(&source, options.auto_identifiers).parse()?;
    let mut document = Document {
        api_version: vec![1, 23, 1, 2],
        blocks: parsed.blocks,
        ..Document::empty()
    };
    // The first placeholder for a key wins.
    for (key, value) in parsed.meta {
        document
            .metadata
            .entry(key)
            .or_insert(MetaValue::Inlines(value));
    }
    if options.east_asian_line_breaks {
        for value in document.metadata.values_mut() {
            east_asian_meta(value);
        }
        east_asian_blocks(&mut document.blocks);
    }
    Ok(document)
}

/// Pandoc's text-source preparation for this reader.
fn normalize(input: &str, tab_stop: usize, preserve_tabs: bool) -> Result<String, String> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut out = String::with_capacity(input.len() + 1);
    for line in input.split_inclusive('\n') {
        let mut column = 0;
        for ch in line.chars() {
            match ch {
                '\r' => {}
                '\t' if preserve_tabs => {
                    out.push('\t');
                    column += 1;
                }
                '\t' => {
                    let width = tab_stop - column % tab_stop;
                    if out.len().saturating_add(width) > MAX_NORMALIZED_SOURCE_BYTES {
                        return Err("normalized source exceeds the 128 MiB reader limit".to_owned());
                    }
                    out.extend(std::iter::repeat_n(' ', width));
                    column += width;
                }
                '\n' => {
                    out.push('\n');
                    column = 0;
                }
                _ => {
                    out.push(ch);
                    column += 1;
                }
            }
        }
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

/// East Asian wide or fullwidth character (display width 2).
fn is_wide(ch: char) -> bool {
    matches!(ch as u32,
        0x1100..=0x115F
        | 0x231A..=0x231B
        | 0x2329..=0x232A
        | 0x23E9..=0x23EC
        | 0x23F0
        | 0x23F3
        | 0x25FD..=0x25FE
        | 0x2614..=0x2615
        | 0x2648..=0x2653
        | 0x267F
        | 0x2693
        | 0x26A1
        | 0x26AA..=0x26AB
        | 0x26BD..=0x26BE
        | 0x26C4..=0x26C5
        | 0x26CE
        | 0x26D4
        | 0x26EA
        | 0x26F2..=0x26F3
        | 0x26F5
        | 0x26FA
        | 0x26FD
        | 0x2705
        | 0x270A..=0x270B
        | 0x2728
        | 0x274C
        | 0x274E
        | 0x2753..=0x2755
        | 0x2757
        | 0x2795..=0x2797
        | 0x27B0
        | 0x27BF
        | 0x2B1B..=0x2B1C
        | 0x2B50
        | 0x2B55
        | 0x2E80..=0x303E
        | 0x3041..=0x33FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE10..=0xFE19
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x16FE0..=0x16FE4
        | 0x17000..=0x18CFF
        | 0x1B000..=0x1B2FF
        | 0x1F004
        | 0x1F0CF
        | 0x1F18E
        | 0x1F191..=0x1F19A
        | 0x1F200..=0x1F251
        | 0x1F300..=0x1F64F
        | 0x1F680..=0x1F6FF
        | 0x1F900..=0x1F9FF
        | 0x1FA70..=0x1FAFF
        | 0x20000..=0x2FFFD
        | 0x30000..=0x3FFFD)
}

/// Pandoc's `eastAsianLineBreakFilter`, applied bottom-up.
fn east_asian_inlines(inlines: &mut Vec<Inline>) {
    for inline in inlines.iter_mut() {
        match inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _) => east_asian_inlines(children),
            Inline::Note(blocks) => east_asian_blocks(blocks),
            _ => {}
        }
    }
    // The rewrite runs on every list suffix, shortest first (SYB `everywhere`).
    let mut start = inlines.len().saturating_sub(2);
    while start > 0 {
        start -= 1;
        if start + 2 < inlines.len() && matches!(inlines[start + 1], Inline::SoftBreak) {
            let before = inlines::stringify(std::slice::from_ref(&inlines[start]));
            let after = inlines::stringify(std::slice::from_ref(&inlines[start + 2]));
            if before.chars().last().is_some_and(is_wide)
                && after.chars().next().is_some_and(is_wide)
            {
                inlines.remove(start + 1);
            }
        }
    }
}

pub(crate) fn east_asian_blocks(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                east_asian_inlines(inlines)
            }
            Block::LineBlock(lines) => lines.iter_mut().for_each(east_asian_inlines),
            Block::BlockQuote(children) | Block::Div(_, children) => east_asian_blocks(children),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                items.iter_mut().for_each(|item| east_asian_blocks(item))
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    east_asian_inlines(term);
                    definitions
                        .iter_mut()
                        .for_each(|definition| east_asian_blocks(definition));
                }
            }
            Block::Table(table) => {
                if let Some(short) = &mut table.caption.short {
                    east_asian_inlines(short);
                }
                east_asian_blocks(&mut table.caption.long);
                let rows = table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut());
                for row in rows {
                    for cell in &mut row.cells {
                        east_asian_blocks(&mut cell.blocks);
                    }
                }
            }
            Block::Figure(_, caption, children) => {
                east_asian_blocks(&mut caption.long);
                east_asian_blocks(children);
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}

pub(crate) fn east_asian_meta(value: &mut MetaValue) {
    match value {
        MetaValue::Inlines(inlines) => east_asian_inlines(inlines),
        MetaValue::Blocks(blocks) => east_asian_blocks(blocks),
        MetaValue::List(values) => values.iter_mut().for_each(east_asian_meta),
        MetaValue::Map(values) => values.values_mut().for_each(east_asian_meta),
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
}
