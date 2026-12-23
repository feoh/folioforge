mod blocks;
mod inlines;

use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{Block, Document, Inline, MediaReference, MetaValue};
use folio_core::resource::{ConversionContext, ResolvedResource};

pub const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;
const MAX_LINES: usize = 100_000;

fn normalize_source(
    source: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<std::borrow::Cow<'_, str>, FormatError> {
    if tab_stop == 0 {
        return Err(FormatError::new(
            "org",
            "tab stop must be greater than zero",
        ));
    }
    if !source.contains('\r') && !source.contains('\t') && !source.starts_with('\u{feff}') {
        return Ok(std::borrow::Cow::Borrowed(source));
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut normalized = String::with_capacity(source.len().min(MAX_INPUT_BYTES));
    let mut column = 0usize;
    for ch in source.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\t' && !preserve_tabs {
            let width = tab_stop - column % tab_stop;
            if normalized.len().saturating_add(width) > MAX_INPUT_BYTES {
                return Err(FormatError::new(
                    "org",
                    "expanded source exceeds the 8 MiB reader limit",
                ));
            }
            normalized.extend(std::iter::repeat_n(' ', width));
            column = column.saturating_add(width);
        } else {
            if normalized.len().saturating_add(ch.len_utf8()) > MAX_INPUT_BYTES {
                return Err(FormatError::new(
                    "org",
                    "normalized source exceeds the 8 MiB reader limit",
                ));
            }
            normalized.push(ch);
            if ch == '\n' {
                column = 0;
            } else {
                column = column.saturating_add(1);
            }
        }
    }
    Ok(std::borrow::Cow::Owned(normalized))
}
const MAX_NESTING: usize = 64;

#[derive(Clone, Copy, Debug, Default)]
struct Extensions {
    smart: bool,
    smart_quotes: bool,
    special_strings: bool,
    task_lists: bool,
    fancy_lists: bool,
    auto_identifiers: bool,
    citations: bool,
    /// Export settings of the document.
    scripts: bool,
    braced_scripts_only: bool,
    entities: bool,
    emphasis: bool,
    notes: bool,
}

impl Extensions {
    fn from_options(options: &FormatOptions) -> Result<Self, FormatError> {
        let mut ext = Self {
            special_strings: true,
            task_lists: true,
            auto_identifiers: true,
            citations: true,
            scripts: true,
            entities: true,
            emphasis: true,
            notes: true,
            ..Self::default()
        };
        let mut seen = std::collections::HashSet::new();
        for override_ in &options.extensions {
            if !Self::supports(&override_.name) {
                return Err(FormatError::new(
                    "org",
                    format!("unsupported extension {:?}", override_.name),
                ));
            }
            if !seen.insert(override_.name.as_str()) {
                return Err(FormatError::new(
                    "org",
                    format!(
                        "extension {:?} was specified more than once",
                        override_.name
                    ),
                ));
            }
            match override_.name.as_str() {
                "citations" => ext.citations = override_.enabled,
                "auto_identifiers" => ext.auto_identifiers = override_.enabled,
                "smart" => ext.smart = override_.enabled,
                "smart_quotes" => ext.smart_quotes = override_.enabled,
                "special_strings" => ext.special_strings = override_.enabled,
                "task_lists" => ext.task_lists = override_.enabled,
                "fancy_lists" => ext.fancy_lists = override_.enabled,
                _ => unreachable!("supports and dispatch must stay synchronized"),
            }
        }
        Ok(ext)
    }

    fn supports(name: &str) -> bool {
        matches!(
            name,
            "auto_identifiers"
                | "citations"
                | "fancy_lists"
                | "smart"
                | "smart_quotes"
                | "special_strings"
                | "task_lists"
        )
    }

    fn smart_quotes(self) -> bool {
        self.smart || self.smart_quotes
    }

    fn special_strings(self) -> bool {
        self.smart || self.special_strings
    }
}

#[derive(Clone, Copy, Debug)]
pub struct OrgReader;

impl Reader for OrgReader {
    fn supports_extension(&self, name: &str) -> bool {
        Extensions::supports(name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        if source.len() > MAX_INPUT_BYTES {
            return Err(FormatError::new("org", "input exceeds 8 MiB limit"));
        }
        let source = std::str::from_utf8(source).map_err(|error| {
            FormatError::new("org", format!("input is not valid UTF-8: {error}"))
        })?;
        let source =
            normalize_source(source, options.tab_stop.unwrap_or(4), options.preserve_tabs)?;
        let lines: Vec<&str> = source.lines().collect();
        if lines.len() > MAX_LINES {
            return Err(FormatError::new("org", "input exceeds 100000 line limit"));
        }
        let extensions = Extensions::from_options(options)?;
        let mut document = blocks::read_document(&lines, extensions)?;
        resolve_org_images(&mut document, context)?;
        Ok(document)
    }
}

fn resolve_org_images(
    document: &mut Document,
    context: &mut ConversionContext,
) -> Result<(), FormatError> {
    let mut assets = Vec::new();
    resolve_org_blocks(&mut document.blocks, context, &mut assets)?;
    for value in document.metadata.values_mut() {
        resolve_org_metadata(value, context, &mut assets)?;
    }
    for (asset, logical_path) in assets {
        let digest = asset.digest;
        document
            .media
            .insert(asset)
            .map_err(|error| FormatError::new("org", error.to_string()))?;
        document.media_references.push(MediaReference {
            logical_path,
            digest,
        });
    }
    Ok(())
}

fn resolve_org_metadata(
    value: &mut MetaValue,
    context: &mut ConversionContext,
    assets: &mut Vec<(folio_core::model::MediaAsset, String)>,
) -> Result<(), FormatError> {
    match value {
        MetaValue::Map(values) => {
            for child in values.values_mut() {
                resolve_org_metadata(child, context, assets)?;
            }
        }
        MetaValue::List(values) => {
            for child in values {
                resolve_org_metadata(child, context, assets)?;
            }
        }
        MetaValue::Inlines(inlines) => resolve_org_inlines(inlines, context, assets)?,
        MetaValue::Blocks(blocks) => resolve_org_blocks(blocks, context, assets)?,
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
    Ok(())
}

fn resolve_org_blocks(
    blocks: &mut [Block],
    context: &mut ConversionContext,
    assets: &mut Vec<(folio_core::model::MediaAsset, String)>,
) -> Result<(), FormatError> {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                resolve_org_inlines(inlines, context, assets)?;
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    resolve_org_inlines(line, context, assets)?;
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                resolve_org_blocks(children, context, assets)?;
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    resolve_org_blocks(item, context, assets)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    resolve_org_inlines(term, context, assets)?;
                    for definition in definitions {
                        resolve_org_blocks(definition, context, assets)?;
                    }
                }
            }
            Block::Table(table) => {
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        resolve_org_blocks(&mut cell.blocks, context, assets)?;
                    }
                }
            }
            Block::Figure(_, caption, children) => {
                if let Some(short) = &mut caption.short {
                    resolve_org_inlines(short, context, assets)?;
                }
                resolve_org_blocks(&mut caption.long, context, assets)?;
                resolve_org_blocks(children, context, assets)?;
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
    Ok(())
}

fn resolve_org_inlines(
    inlines: &mut [Inline],
    context: &mut ConversionContext,
    assets: &mut Vec<(folio_core::model::MediaAsset, String)>,
) -> Result<(), FormatError> {
    for inline in inlines {
        match inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _) => resolve_org_inlines(children, context, assets)?,
            Inline::Image(_, children, target) => {
                resolve_org_inlines(children, context, assets)?;
                // Resource access is capability-gated. If the caller has not
                // granted this local path, keep the image reference in the AST
                // and leave the media side table empty rather than widening
                // filesystem access or rejecting otherwise readable Org text.
                if let Ok(ResolvedResource::Embedded { asset, .. }) = context.resolve(&target.url) {
                    let logical_path = asset.logical_paths.first().cloned().ok_or_else(|| {
                        FormatError::new("org", "resolved image has no logical media path")
                    })?;
                    assets.push((asset, logical_path));
                }
            }
            Inline::Cite(citations, children) => {
                resolve_org_inlines(children, context, assets)?;
                for citation in citations {
                    resolve_org_inlines(&mut citation.prefix, context, assets)?;
                    resolve_org_inlines(&mut citation.suffix, context, assets)?;
                }
            }
            Inline::Note(blocks) => resolve_org_blocks(blocks, context, assets)?,
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
    Ok(())
}
