//! Dialect options and the entry point of the Markdown reader.
use folio_core::model::{Block, Document};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::OnceLock;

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
    extensions: HashMap<String, bool>,
    pub max_depth: usize,
    /// Pandoc's default reader line width, used by grid-table column widths.
    pub columns: usize,
    /// Tab stop used for indentation and code-block content normalization.
    pub tab_stop: usize,
    pub reading: crate::registry::ReadingOptions,
}

fn pinned_format_inventory() -> &'static serde_json::Value {
    static INVENTORY: OnceLock<serde_json::Value> = OnceLock::new();
    INVENTORY.get_or_init(|| {
        serde_json::from_str(include_str!("../../../compat/3.14/manifest.json"))
            .expect("the checked-in Pandoc compatibility inventory is valid JSON")
    })
}

impl Default for MarkdownOptions {
    fn default() -> Self {
        Self::for_format("markdown").expect("pinned Markdown profile exists")
    }
}

impl MarkdownOptions {
    /// Construct the reader defaults recorded in the pinned Pandoc inventory.
    pub fn for_format(format: &str) -> Result<Self, MarkdownError> {
        Self::pinned("readers", format)
    }

    /// Construct the writer defaults recorded in the pinned Pandoc inventory.
    pub fn for_writer_format(format: &str) -> Result<Self, MarkdownError> {
        Self::pinned("writers", format)
    }

    fn pinned(direction: &str, format: &str) -> Result<Self, MarkdownError> {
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
        );
        let extensions = pinned_format_inventory()[direction]
            .as_array()
            .filter(|_| known)
            .and_then(|formats| formats.iter().find(|entry| entry["name"] == format))
            .and_then(|entry| entry["extensions"].as_array())
            .ok_or_else(|| MarkdownError {
                line: 0,
                message: format!("unknown Markdown profile {format:?}"),
            })?
            .iter()
            .filter_map(|extension| {
                Some((
                    extension["name"].as_str()?.to_owned(),
                    extension["enabled"].as_bool()?,
                ))
            })
            .collect();
        Ok(Self {
            extensions,
            max_depth: DEFAULT_MAX_DEPTH,
            columns: 72,
            tab_stop: 4,
            reading: crate::registry::ReadingOptions::default(),
        })
    }

    /// Whether the format has the extension and this implementation honors it.
    pub fn supports_extension(&self, name: &str) -> bool {
        const NOT_IMPLEMENTED: &[&str] = &["gutenberg", "rebase_relative_paths", "sourcepos"];
        self.extensions.contains_key(name) && !NOT_IMPLEMENTED.contains(&name)
    }

    /// Apply Pandoc-style ordered `+extension` / `-extension` overrides.
    pub fn apply_overrides(
        mut self,
        overrides: &[crate::registry::ExtensionOverride],
    ) -> Result<Self, MarkdownError> {
        for override_ in overrides {
            if !self.supports_extension(&override_.name) {
                return Err(MarkdownError {
                    line: 0,
                    message: format!("unknown Markdown extension {:?}", override_.name),
                });
            }
            *self
                .extensions
                .get_mut(&override_.name)
                .expect("supported extension is present in the format profile") = override_.enabled;
        }
        Ok(self)
    }

    pub fn extension_enabled(&self, name: &str) -> bool {
        self.extensions.get(name).copied().unwrap_or(false)
    }

    pub fn set_extension(&mut self, name: &str, enabled: bool) -> Result<(), MarkdownError> {
        if !self.supports_extension(name) {
            return Err(MarkdownError {
                line: 0,
                message: format!("unknown Markdown extension {name:?}"),
            });
        }
        *self
            .extensions
            .get_mut(name)
            .expect("supported extension is present in the format profile") = enabled;
        Ok(())
    }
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
