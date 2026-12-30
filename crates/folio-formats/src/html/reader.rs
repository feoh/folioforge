//! HTML reader.

mod builder;
mod elements;
mod inlines;
mod parser;
mod smart;
mod tables;

use super::tags::{Tag, tag_starts, tokenize};
use crate::extensions::Extensions;
use crate::native::quoted;
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::source_place::SourceName;
use builder::Inlines;
use folio_core::model::{Block, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;
use parser::{Missing, NoteSource, Parser, epub_type, matching_end, note_sources};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

const MAX_SOURCE_BYTES: usize = folio_core::resource::MAX_INPUT_BYTES as usize;

pub struct HtmlReader;

impl Reader for HtmlReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        self.read_with(
            source,
            options,
            Extensions::of_reader("html", options)?,
            context,
        )
    }
}

impl HtmlReader {
    pub(crate) fn read_with(
        &self,
        source: &[u8],
        options: &FormatOptions,
        extensions: Extensions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let fail = |message: String| FormatError::new("html", message);
        if source.len() > MAX_SOURCE_BYTES {
            return Err(fail(format!(
                "input exceeds the {MAX_SOURCE_BYTES} byte limit"
            )));
        }
        let source = std::str::from_utf8(source)
            .map_err(|error| fail(format!("input is not UTF-8: {error}")))?;
        let tab_stop = options.tab_stop.unwrap_or(4);
        let source = normalize_source(source, tab_stop, options.preserve_tabs).map_err(fail)?;
        let tags = tokenize(&source);
        let notes = note_sources(&tags, extensions.has("epub_html_exts"));
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        let base = read_metadata(
            &tags,
            &Parser::new(&tags, &notes, &extensions),
            &mut document,
        );
        let main_parts = if extensions.has("native_divs") {
            main_elements(&tags)
        } else {
            Vec::new()
        };
        if main_parts.is_empty() {
            let mut parser = Parser::new(&tags, &notes, &extensions);
            parser.base.clone_from(&base);
            parser.skipped = context.wants_information().then(Vec::new);
            document.blocks = parser.document_blocks();
            warn_of_missing(&parser, &source, context);
            check(parser)?;
        }
        // Pandoc reads the whole page before it keeps the main part, so what is
        // missing elsewhere counts, too.
        let has_warnings =
            || context.wants_information() || tags.iter().any(|tag| can_miss(tag, &notes));
        if !main_parts.is_empty() && has_warnings() {
            let mut parser = Parser::new(&tags, &notes, &extensions);
            parser.skipped = context.wants_information().then(Vec::new);
            parser.document_blocks();
            warn_of_missing(&parser, &source, context);
        }
        let mut parser = Parser::new(&tags, &notes, &extensions);
        parser.base = base;
        for part in main_parts {
            document.blocks.extend(parser.blocks_within(part));
        }
        check(parser)?;
        if let [Block::Div(attr, blocks)] = document.blocks.as_mut_slice()
            && attr.identifier.is_empty()
            && attr.classes.is_empty()
            && attr
                .key_values
                .iter()
                .any(|(key, value)| key == "role" && value == "main")
        {
            document.blocks = std::mem::take(blocks);
        }
        crate::passes::assign_header_ids_in_place(
            &mut document.blocks,
            crate::passes::IdentifierOptions {
                enabled: extensions.has("auto_identifiers"),
                gfm: extensions.has("gfm_auto_identifiers"),
                ascii_only: extensions.has("ascii_identifiers"),
            },
        );
        drop_repeated_identifiers(&mut document.blocks);
        crate::md::media::resolve_embedded_images(&mut document, context, "html")?;
        Ok(document)
    }
}

/// A heading that starts a container needs no identifier of its own when the
/// container already has the same one.
fn drop_repeated_identifiers(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Div(attr, children) => {
                if let Some(Block::Header(_, heading, _)) = children.first_mut()
                    && heading.identifier == attr.identifier
                {
                    heading.identifier.clear();
                }
                drop_repeated_identifiers(children);
            }
            Block::BlockQuote(children) => drop_repeated_identifiers(children),
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                items
                    .iter_mut()
                    .for_each(|item| drop_repeated_identifiers(item));
            }
            _ => {}
        }
    }
}

fn check(parser: Parser<'_>) -> Result<(), FormatError> {
    match parser.error {
        Some(message) => Err(FormatError::new("html", message)),
        None => Ok(()),
    }
}

/// Whether the tag can refer to a note or a page that is not there.
fn can_miss(tag: &Tag, notes: &HashMap<String, NoteSource>) -> bool {
    let Tag::Open(open) = tag else {
        return false;
    };
    match open.name.as_str() {
        "a" => {
            let id = open
                .attribute("href")
                .and_then(|href| href.strip_prefix('#'));
            (open.has_role("doc-noteref") || epub_type(open) == "noteref")
                && id.is_some_and(|id| !notes.contains_key(id))
        }
        "iframe" => open.attribute("src").is_some(),
        _ => false,
    }
}

/// Warn of what the document names and does not have, and name the tags that
/// were passed over.
fn warn_of_missing(parser: &Parser<'_>, source: &str, context: &mut ConversionContext) {
    let missing = &parser.missing;
    let skipped = parser.skipped.as_deref().unwrap_or_default();
    if missing.is_empty() && skipped.is_empty() {
        return;
    }
    let name = SourceName::of_file("input");
    // Where the tags start is of interest only here.
    let places = tag_places(source);
    let place_of = |index: usize| {
        let (line, column) = places[index.min(places.len() - 1)];
        name.place(line, column)
    };
    let mut frames = missing
        .iter()
        .filter_map(|(index, missing)| match missing {
            Missing::Frame(address) => Some((*index, address)),
            Missing::Note(_) => None,
        })
        .peekable();
    let warn_of_frame = |address: &str, context: &mut ConversionContext| {
        context.warn_of_mistake(format!(
            "Could not fetch resource {address}: Could not fetch {address}\n  \
             InvalidUrlException {} \"Invalid URL\"",
            quoted(address)
        ));
    };
    for (index, markup) in skipped {
        while let Some((_, address)) = frames.next_if(|(frame, _)| frame <= index) {
            warn_of_frame(address, context);
        }
        context.record_skipped(markup, &place_of(*index));
    }
    for (_, address) in frames {
        warn_of_frame(address, context);
    }
    // Pandoc reads the notes after everything else.
    let mut notes = HashMap::new();
    for (index, missing) in missing {
        let Missing::Note(id) = missing else {
            continue;
        };
        // Pandoc names the place of the first reference to the note.
        let place = notes.entry(id).or_insert_with(|| place_of(*index));
        context.warn_of_mistake(format!("Reference not found for '{id}' at {place}"));
    }
}

/// Line and column of each tag of a page, and of its end, from 0.
fn tag_places(source: &str) -> Vec<(usize, usize)> {
    let (mut last, mut line, mut column) = (0, 0, 0);
    let ends = std::iter::once(source.len());
    let starts = tag_starts(source).into_iter().chain(ends);
    let places = starts.map(|start| {
        for character in source[last..start].chars() {
            (line, column) = match character {
                '\n' => (line + 1, 0),
                _ => (line, column + 1),
            };
        }
        last = start;
        (line, column)
    });
    places.collect()
}

/// The elements a page marks as its main content; the rest is navigation.
fn main_elements(tags: &[Tag]) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let mut end = 0;
    for (start, tag) in tags.iter().enumerate() {
        let Tag::Open(open) = tag else {
            continue;
        };
        let is_main = match open.name.as_str() {
            "main" => {
                matches!(open.attribute("role"), None | Some("main"))
                    && !epub_type(open).contains("titlepage")
            }
            "div" | "section" => open.has_role("main") && !epub_type(open).contains("titlepage"),
            "aside" | "header" => open.has_role("main"),
            _ => false,
        };
        if is_main && start >= end {
            end = (matching_end(tags, start) + 1).min(tags.len());
            parts.push(start..end);
        }
    }
    parts
}

/// Read the document head and return the base address, if it has one.
fn read_metadata(tags: &[Tag], parser: &Parser<'_>, document: &mut Document) -> Option<String> {
    let mut base = None;
    let mut head_end = 0;
    for (index, tag) in tags.iter().enumerate() {
        let Tag::Open(open) = tag else {
            continue;
        };
        match open.name.as_str() {
            "html" | "body" => {
                if let Some(language) = open
                    .attribute("lang")
                    .or_else(|| open.attribute("xml:lang"))
                {
                    let language = MetaValue::Inlines(vec![Inline::Str(language.to_owned())]);
                    document.metadata.insert("lang".into(), language);
                }
            }
            "head" => head_end = matching_end(tags, index),
            "title" if index < head_end => {
                let mut title = Inlines::default();
                if let Some(Tag::Text(text)) = tags.get(index + 1) {
                    parser.text(text, &mut title);
                }
                let title = title.trimmed();
                if !title.is_empty() {
                    document
                        .metadata
                        .insert("title".into(), MetaValue::Inlines(title));
                }
            }
            "meta" if index < head_end => {
                if let Some(name) = open.attribute("name").filter(|name| !name.is_empty()) {
                    let mut value = Inlines::default();
                    value.push_text(open.attribute("content").unwrap_or_default());
                    add_metadata(document, name, MetaValue::Inlines(value.into_vec()));
                }
            }
            "base" if index < head_end => {
                base = open
                    .attribute("href")
                    .filter(|href| !href.is_empty())
                    .map(str::to_owned)
                    .or(base);
            }
            _ => {}
        }
    }
    base
}

fn add_metadata(document: &mut Document, name: &str, value: MetaValue) {
    match document.metadata.get_mut(name) {
        Some(MetaValue::List(values)) => values.push(value),
        Some(existing) => {
            let first = std::mem::replace(existing, MetaValue::List(Vec::new()));
            *existing = MetaValue::List(vec![first, value]);
        }
        None => {
            document.metadata.insert(name.to_owned(), value);
        }
    }
}

fn normalize_source(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<Cow<'_, str>, String> {
    if tab_stop == 0 {
        return Err("tab stop must be greater than zero".into());
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    if !source.contains('\r') && (preserve_tabs || !source.contains('\t')) {
        return Ok(Cow::Borrowed(source));
    }
    let mut normalized = String::with_capacity(source.len());
    let mut column = 0usize;
    for ch in source.chars() {
        let additional = match ch {
            '\r' => 0,
            '\t' if !preserve_tabs => tab_stop - column % tab_stop,
            _ => ch.len_utf8(),
        };
        if normalized.len().saturating_add(additional) > MAX_SOURCE_BYTES {
            return Err(format!(
                "normalized input exceeds the {MAX_SOURCE_BYTES} byte limit"
            ));
        }
        match ch {
            '\r' => {}
            '\n' => {
                normalized.push(ch);
                column = 0;
            }
            '\t' if !preserve_tabs => {
                // Pandoc expands literal tabs before HTML tokenization, so
                // the column includes markup and character references.
                normalized.extend(std::iter::repeat_n(' ', additional));
                column = column.saturating_add(additional);
            }
            _ => {
                normalized.push(ch);
                column = column.saturating_add(1);
            }
        }
    }
    Ok(Cow::Owned(normalized))
}
