//! Dialect options and the entry point of the Markdown reader.
use crate::extensions::Extensions;
use crate::registry::Direction;
use folio_core::model::{Block, Document, MetaValue};
use std::collections::BTreeMap;
use std::fmt;

const DEFAULT_MAX_DEPTH: usize = 512;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarkdownError {
    pub line: usize,
    pub message: String,
}
impl fmt::Display for MarkdownError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            f.write_str(&self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}
impl std::error::Error for MarkdownError {}

#[derive(Clone, Debug, PartialEq)]
pub struct LinkDefinition {
    pub label: String,
    pub target: folio_core::model::Target,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FootnoteDefinition {
    pub label: String,
    pub blocks: Vec<Block>,
    pub line: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeferredDefinitions {
    pub links: BTreeMap<String, LinkDefinition>,
    pub footnotes: BTreeMap<String, FootnoteDefinition>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedMarkdown {
    pub document: Document,
    pub deferred: DeferredDefinitions,
    pub warnings: Vec<MarkdownWarning>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarkdownWarning {
    pub line: usize,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct MarkdownOptions {
    extensions: Extensions,
    pub max_depth: usize,
    /// Pandoc's default reader line width, used by grid-table column widths.
    pub columns: usize,
    /// Tab stop used for indentation and code-block content normalization.
    pub tab_stop: usize,
    pub reading: crate::registry::ReadingOptions,
    /// Directory to put before relative link targets.
    pub link_base: Option<String>,
    /// The first line, from 0, and the name of each input, for warnings.
    pub inputs: Vec<(usize, String)>,
}

impl Default for MarkdownOptions {
    fn default() -> Self {
        Self::for_format("markdown").expect("pinned Markdown profile exists")
    }
}

impl MarkdownOptions {
    /// Construct the reader defaults recorded in the pinned Pandoc inventory.
    pub fn for_format(format: &str) -> Result<Self, MarkdownError> {
        Self::pinned(Direction::Input, format)
    }

    /// Construct the writer defaults recorded in the pinned Pandoc inventory.
    pub fn for_writer_format(format: &str) -> Result<Self, MarkdownError> {
        Self::pinned(Direction::Output, format)
    }

    fn pinned(direction: Direction, format: &str) -> Result<Self, MarkdownError> {
        let known = matches!(
            format,
            "markdown"
                | "markdown_strict"
                | "markdown_mmd"
                | "markdown_phpextra"
                | "markdown_github"
                | "commonmark"
                | "commonmark_x"
                | "gfm"
                | "ipynb"
                | "markua"
                | "plain"
        );
        if !known {
            return Err(MarkdownError {
                line: 0,
                message: format!("unknown Markdown profile {format:?}"),
            });
        }
        Ok(Self {
            extensions: Extensions::defaults(direction, format),
            max_depth: DEFAULT_MAX_DEPTH,
            columns: 72,
            tab_stop: 4,
            reading: crate::registry::ReadingOptions::default(),
            link_base: None,
            inputs: Vec::new(),
        })
    }

    /// Apply Pandoc-style ordered `+extension` / `-extension` overrides.
    pub fn apply_overrides(
        mut self,
        overrides: &[crate::registry::ExtensionOverride],
    ) -> Result<Self, MarkdownError> {
        for override_ in overrides {
            self.set_extension(&override_.name, override_.enabled)?;
        }
        Ok(self)
    }

    pub fn extension_enabled(&self, name: &str) -> bool {
        self.extensions.has(name)
    }

    pub fn set_extension(&mut self, name: &str, enabled: bool) -> Result<(), MarkdownError> {
        if !self.extensions.set(name, enabled) {
            return Err(MarkdownError {
                line: 0,
                message: format!("unknown Markdown extension {name:?}"),
            });
        }
        Ok(())
    }
}

/// Read a YAML or JSON metadata file for a document in `format`. Its strings are
/// Markdown: with the extensions of the document if `format` is `markdown` or
/// `commonmark`, else with those of `markdown`.
pub fn parse_metadata_file(
    source: &str,
    format: &str,
    options: &crate::registry::FormatOptions,
) -> Result<MetaValue, MarkdownError> {
    let mut markdown = if matches!(format, "markdown" | "commonmark") {
        MarkdownOptions::for_format(format)?.apply_overrides(&options.extensions)?
    } else {
        MarkdownOptions::default()
    };
    markdown.columns = options.columns;
    markdown.tab_stop = options.tab_stop.unwrap_or(markdown.tab_stop);
    markdown.reading = options.reading.clone();
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    crate::md::parser::metadata_file(source, &markdown)
}

/// Parse a document in one of Pandoc's Markdown dialects.
pub fn parse(source: &str, options: &MarkdownOptions) -> Result<ParsedMarkdown, MarkdownError> {
    if options.tab_stop == 0 {
        return Err(MarkdownError {
            line: 0,
            message: "tab stop must be greater than zero".into(),
        });
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let parsed = crate::md::parser::parse(source, options)?;
    let mut document = Document::empty();
    document.api_version = vec![1, 23, 1, 2];
    document.metadata = parsed.metadata;
    document.blocks = parsed.blocks;
    Ok(ParsedMarkdown {
        document,
        deferred: DeferredDefinitions {
            links: parsed
                .links
                .into_iter()
                .map(|(key, label, target, line)| {
                    let definition = LinkDefinition {
                        label,
                        target,
                        line,
                    };
                    (key, definition)
                })
                .collect(),
            footnotes: parsed
                .footnotes
                .into_iter()
                .map(|(key, label, blocks, line)| {
                    let definition = FootnoteDefinition {
                        label,
                        blocks,
                        line,
                    };
                    (key, definition)
                })
                .collect(),
        },
        warnings: parsed.warnings,
    })
}
