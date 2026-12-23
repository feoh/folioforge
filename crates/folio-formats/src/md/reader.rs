use crate::markdown::{MarkdownOptions, parse};
use std::borrow::Cow;

const MAX_NORMALIZED_SOURCE_BYTES: usize = 128 * 1024 * 1024;
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::Document;
use folio_core::resource::ConversionContext;

/// A profile-aware adapter for one Pandoc Markdown input format.
#[derive(Clone, Copy, Debug)]
pub struct MarkdownReader {
    format: &'static str,
}

impl MarkdownReader {
    pub const fn new(format: &'static str) -> Self {
        Self { format }
    }

    pub const fn format(&self) -> &'static str {
        self.format
    }
}

pub(crate) fn normalize_source(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<Cow<'_, str>, String> {
    if !source.contains('\r') && !source.contains('\t') {
        return Ok(Cow::Borrowed(source));
    }
    let has_bom = source.starts_with('\u{feff}');
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    if preserve_tabs {
        return normalize_preserved_tabs(source, has_bom, tab_stop);
    }
    let mut normalized = String::with_capacity(source.len() + usize::from(has_bom) * 3);
    if has_bom {
        normalized.push('\u{feff}');
    }
    let mut column = 0usize;
    for ch in source.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\t' {
            let spaces = tab_stop - column % tab_stop;
            if normalized.len().saturating_add(spaces) > MAX_NORMALIZED_SOURCE_BYTES {
                return Err("expanded markdown input exceeds the 128 MiB source limit".into());
            }
            normalized.extend(std::iter::repeat_n(' ', spaces));
            column = column.saturating_add(spaces);
        } else {
            if normalized.len().saturating_add(ch.len_utf8()) > MAX_NORMALIZED_SOURCE_BYTES {
                return Err("normalized markdown input exceeds the 128 MiB source limit".into());
            }
            normalized.push(ch);
            if ch == '\n' {
                column = 0;
            } else {
                column = column.saturating_add(1);
            }
        }
    }
    Ok(Cow::Owned(normalized))
}

fn normalize_preserved_tabs<'a>(
    source: &'a str,
    has_bom: bool,
    tab_stop: usize,
) -> Result<Cow<'a, str>, String> {
    let mut normalized = String::with_capacity(source.len() + usize::from(has_bom) * 3);
    if has_bom {
        normalized.push('\u{feff}');
    }
    let mut fence: Option<(char, usize)> = None;
    for raw_line in source.split_inclusive('\n') {
        let line = raw_line.trim_end_matches('\n').replace('\r', "");
        let newline = raw_line.ends_with('\n');
        if let Some((marker, minimum)) = fence {
            normalized.push_str(&line);
            if let Some((close_marker, count)) = fence_marker(&line)
                && close_marker == marker
                && count >= minimum
            {
                fence = None;
            }
        } else {
            let mut chars = line.chars().peekable();
            let mut spaces = 0usize;
            while chars.peek() == Some(&' ') {
                chars.next();
                spaces += 1;
            }
            let mut expanded = " ".repeat(spaces);
            if spaces == 0 && chars.peek() == Some(&'\t') {
                if normalized.len().saturating_add(tab_stop) > MAX_NORMALIZED_SOURCE_BYTES {
                    return Err("expanded markdown input exceeds the 128 MiB source limit".into());
                }
                chars.next();
                expanded.push_str(&" ".repeat(tab_stop));
            }
            expanded.extend(chars);
            if normalized.len().saturating_add(expanded.len()) > MAX_NORMALIZED_SOURCE_BYTES {
                return Err("normalized markdown input exceeds the 128 MiB source limit".into());
            }
            if normalized.len().saturating_add(expanded.len()) > MAX_NORMALIZED_SOURCE_BYTES {
                return Err("normalized markdown input exceeds the 128 MiB source limit".into());
            }
            normalized.push_str(&expanded);
            if let Some((marker, count)) = fence_marker(&expanded) {
                fence = Some((marker, count));
            }
        }
        if newline {
            normalized.push('\n');
        }
        if normalized.len() > MAX_NORMALIZED_SOURCE_BYTES {
            return Err("normalized markdown input exceeds the 128 MiB source limit".into());
        }
    }
    Ok(Cow::Owned(normalized))
}

fn fence_marker(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start_matches(' ');
    if line.len().saturating_sub(trimmed.len()) > 3 {
        return None;
    }
    let marker = trimmed.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|ch| *ch == marker).count();
    (count >= 3).then_some((marker, count))
}

impl Reader for MarkdownReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let source = std::str::from_utf8(source).map_err(|error| {
            FormatError::new(self.format, format!("input is not valid UTF-8: {error}"))
        })?;
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(FormatError::new(
                self.format,
                "tab stop must be greater than zero",
            ));
        }
        let source = normalize_source(source, tab_stop, options.preserve_tabs)
            .map_err(|message| FormatError::new(self.format, message))?;
        let mut markdown_options = MarkdownOptions::for_format(self.format)
            .and_then(|markdown_options| markdown_options.apply_overrides(&options.extensions))
            .map_err(|error| FormatError::new(self.format, error.to_string()))?;
        markdown_options.columns = options.columns;
        if let Some(tab_stop) = options.tab_stop {
            markdown_options.tab_stop = tab_stop;
        }
        markdown_options.reading = options.reading.clone();
        if markdown_options.extension_enabled("rebase_relative_paths") {
            markdown_options.link_base = context
                .source()
                .and_then(|source| source.rsplit_once('/'))
                .map(|(directory, _)| directory.to_owned())
                .filter(|directory| directory != ".");
        }
        let parsed = parse(&source, &markdown_options)
            .map_err(|error| FormatError::new(self.format, error.to_string()))?;
        let mut document = parsed.document;
        crate::walk::add_image_extension(
            &mut document.blocks,
            &options.reading.default_image_extension,
        );
        super::media::resolve_embedded_images(&mut document, context, self.format)?;
        if markdown_options.extension_enabled("east_asian_line_breaks") {
            crate::common::east_asian::remove_soft_breaks(&mut document);
        }
        Ok(document)
    }
}
