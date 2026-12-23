//! HTML reader.

mod builder;
mod elements;
mod inlines;
mod parser;
mod smart;
mod tables;

use super::tags::{Tag, tokenize};
use crate::registry::{FormatError, FormatOptions, Reader};
use builder::Inlines;
use folio_core::model::{Block, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;
use parser::{Parser, epub_type, matching_end, note_sources};
use std::borrow::Cow;
use std::ops::Range;

const MAX_SOURCE_BYTES: usize = folio_core::resource::MAX_INPUT_BYTES as usize;

pub struct HtmlReader;

impl Reader for HtmlReader {
    fn supports_extension(&self, name: &str) -> bool {
        matches!(
            name,
            "auto_identifiers"
                | "ascii_identifiers"
                | "gfm_auto_identifiers"
                | "empty_paragraphs"
                | "epub_html_exts"
                | "line_blocks"
                | "native_divs"
                | "native_spans"
                | "raw_html"
                | "smart"
                | "tex_math_dollars"
                | "tex_math_double_backslash"
                | "tex_math_single_backslash"
        )
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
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
        let has_extension = |name: &str, default: bool| {
            options
                .extensions
                .iter()
                .rev()
                .find(|extension| extension.name == name)
                .map_or(default, |extension| extension.enabled)
        };
        let tags = tokenize(&source);
        let notes = note_sources(&tags, has_extension("epub_html_exts", false));
        let mut document = Document::empty();
        document.api_version = vec![1, 23, 1, 2];
        let base = read_metadata(&tags, &mut document);
        let main_parts = main_elements(&tags);
        if main_parts.is_empty() {
            let mut parser = Parser::new(&tags, &notes, options);
            parser.base.clone_from(&base);
            document.blocks = parser.document_blocks();
            check(parser)?;
        }
        for part in main_parts {
            let mut parser = Parser::new(&tags[..part.end], &notes, options);
            parser.base.clone_from(&base);
            parser.index = part.start;
            document.blocks.extend(parser.document_blocks());
            check(parser)?;
        }
        if let [Block::Div(attr, blocks)] = document.blocks.as_mut_slice()
            && attr.identifier.is_empty()
            && attr.classes.is_empty()
            && attr.key_values == [("role".to_owned(), "main".to_owned())]
        {
            document.blocks = std::mem::take(blocks);
        }
        crate::passes::assign_header_ids_in_place(
            &mut document.blocks,
            crate::passes::IdentifierOptions {
                enabled: has_extension("auto_identifiers", true),
                gfm: has_extension("gfm_auto_identifiers", false),
                ascii_only: has_extension("ascii_identifiers", false),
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

/// The elements a page marks as its main content; the rest is navigation.
fn main_elements(tags: &[Tag]) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let mut end = 0;
    for (start, tag) in tags.iter().enumerate() {
        let is_main = matches!(tag, Tag::Open(open) if (open.name == "main"
            || (matches!(open.name.as_str(), "div" | "section") && open.has_role("main")))
            && !epub_type(open).contains("titlepage"));
        if is_main && start >= end {
            end = (matching_end(tags, start) + 1).min(tags.len());
            parts.push(start..end);
        }
    }
    parts
}

/// Read the document head and return the base address, if it has one.
fn read_metadata(tags: &[Tag], document: &mut Document) -> Option<String> {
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
                    title.push_text(text);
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
