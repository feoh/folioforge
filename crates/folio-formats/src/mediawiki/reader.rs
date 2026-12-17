//! Registry adapter for the MediaWiki reader.
use super::dialect::{self, IdentifierStyle};
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Document, MetaValue};
use folio_core::resource::ConversionContext;

/// Reader extensions with an observable effect that this adapter implements.
const SUPPORTED_EXTENSIONS: &[&str] = &["auto_identifiers", "gfm_auto_identifiers"];

const DEFAULT_TAB_STOP: usize = 4;
const MAX_NORMALIZED_CHARS: usize = 64 * 1024 * 1024;

/// Stack reserved for the parser thread; the nesting ceiling (the depth quota)
/// needs well under this even in unoptimized builds.
const PARSER_STACK_BYTES: usize = 64 * 1024 * 1024;

pub struct MediaWikiReader;

impl Reader for MediaWikiReader {
    fn supports_extension(&self, name: &str) -> bool {
        SUPPORTED_EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let input = std::str::from_utf8(source).map_err(|error| {
            FormatError::new("mediawiki", format!("input is not valid UTF-8: {error}"))
        })?;
        let mut auto_identifiers = true;
        let mut gfm_identifiers = false;
        for extension in &options.extensions {
            match extension.name.as_str() {
                "auto_identifiers" => auto_identifiers = extension.enabled,
                "gfm_auto_identifiers" => gfm_identifiers = extension.enabled,
                other => {
                    return Err(FormatError::new(
                        "mediawiki",
                        format!("unsupported extension {other:?}"),
                    ));
                }
            }
        }
        let style = match (auto_identifiers, gfm_identifiers) {
            (false, _) => IdentifierStyle::Off,
            (true, false) => IdentifierStyle::Pandoc,
            (true, true) => IdentifierStyle::Gfm,
        };
        let tab_stop = options.tab_stop.unwrap_or(DEFAULT_TAB_STOP);
        let normalized = normalize(input, tab_stop, options.preserve_tabs)?;
        // Bound rule recursion by the conversion's structural depth quota so
        // hostile nesting fails cleanly instead of exhausting the stack.
        let max_depth = context.validation_limits().max_depth;
        let parsed =
            parse_on_dedicated_stack(&normalized, style, max_depth)?.map_err(|failure| {
                FormatError::new(
                    "mediawiki",
                    format!(
                        "Error at (line {}, column {}): {}",
                        failure.line, failure.column, failure.message
                    ),
                )
            })?;
        let metadata = parsed
            .behavior_switches
            .into_iter()
            .map(|name| (name, MetaValue::Bool(true)))
            .collect();
        Ok(Document {
            api_version: vec![1, 23, 1, 2],
            metadata,
            blocks: parsed.blocks,
            ..Document::empty()
        })
    }
}

/// Run the recursive-descent parser on a scoped thread with a known stack, so
/// the depth ceiling holds regardless of the caller's (possibly small) stack.
/// Falls back to the current thread if a thread cannot be spawned.
fn parse_on_dedicated_stack(
    source: &[char],
    style: IdentifierStyle,
    max_depth: usize,
) -> Result<Result<dialect::ParsedSource, dialect::ParseFailure>, FormatError> {
    std::thread::scope(|scope| {
        let spawned = std::thread::Builder::new()
            .name("mediawiki-reader".into())
            .stack_size(PARSER_STACK_BYTES)
            .spawn_scoped(scope, || dialect::parse(source, style, max_depth));
        match spawned {
            Ok(handle) => handle.join().map_err(|_| {
                FormatError::new("mediawiki", "internal error: the parser thread panicked")
            }),
            Err(_) => Ok(dialect::parse(source, style, max_depth)),
        }
    })
}

/// Drop a byte-order mark and carriage returns, expand tabs to the selected
/// stop unless preservation was requested, and end the source with a blank line.
fn normalize(input: &str, tab_stop: usize, preserve_tabs: bool) -> Result<Vec<char>, FormatError> {
    if tab_stop == 0 {
        return Err(FormatError::new(
            "mediawiki",
            "tab stop must be greater than 0",
        ));
    }
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    if input.len() > MAX_NORMALIZED_CHARS {
        return Err(FormatError::new(
            "mediawiki",
            "normalized source exceeds the 64 MiB character limit",
        ));
    }
    let mut output = Vec::with_capacity(input.len().saturating_add(2));
    let mut column = 0;
    for ch in input.chars() {
        match ch {
            '\r' => {}
            '\t' if preserve_tabs => {
                if output.len() == MAX_NORMALIZED_CHARS {
                    return Err(FormatError::new(
                        "mediawiki",
                        "normalized source exceeds the 64 MiB character limit",
                    ));
                }
                output.push('\t');
                column += 1;
            }
            '\t' => {
                let width = tab_stop - column % tab_stop;
                if output.len().saturating_add(width) > MAX_NORMALIZED_CHARS {
                    return Err(FormatError::new(
                        "mediawiki",
                        "normalized source exceeds the 64 MiB character limit",
                    ));
                }
                output.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                if output.len() == MAX_NORMALIZED_CHARS {
                    return Err(FormatError::new(
                        "mediawiki",
                        "normalized source exceeds the 64 MiB character limit",
                    ));
                }
                output.push('\n');
                column = 0;
            }
            _ => {
                if output.len() == MAX_NORMALIZED_CHARS {
                    return Err(FormatError::new(
                        "mediawiki",
                        "normalized source exceeds the 64 MiB character limit",
                    ));
                }
                output.push(ch);
                column += 1;
            }
        }
    }
    if output.len().saturating_add(2) > MAX_NORMALIZED_CHARS {
        return Err(FormatError::new(
            "mediawiki",
            "normalized source exceeds the 64 MiB character limit",
        ));
    }
    output.extend(['\n', '\n']);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_expands_tabs_and_appends_a_blank_line() {
        let normalized: String = normalize("\u{feff}a\tb\r\n\tc", 4, false)
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(normalized, "a   b\n    c\n\n");
    }

    #[test]
    fn normalization_honors_width_and_preserves_literal_tabs() {
        let width_two: String = normalize("a\tb", 2, false).unwrap().into_iter().collect();
        assert_eq!(width_two, "a b\n\n");
        let preserved: String = normalize("\ta\tb", 8, true).unwrap().into_iter().collect();
        assert_eq!(preserved, "\ta\tb\n\n");
        assert!(normalize("a\tb", 0, false).is_err());
    }
}
