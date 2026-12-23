//! Typst reader: evaluates the document in a sandbox, then maps the resulting
//! content to blocks and inlines the way Pandoc 3.14 does.
mod document;
mod elements;
mod eval;
mod functions;
mod math;
mod methods;
mod names;
mod show;
pub(crate) mod value;

use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tiki::{IdentifierOptions, IdentifierRegistry};
use document::Converter;
use eval::{Evaluator, Failure};
use folio_core::model::{Document, MediaStore};
use folio_core::resource::ConversionContext;
use std::collections::{BTreeMap, BTreeSet};
use typst_syntax::SyntaxNode;
use typst_syntax::ast::{self, AstNode};

pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;
const MAX_NODES: usize = 2_000_000;
const MAX_DEPTH: usize = 512;
/// Unclosed brackets and markup the parser may see.
const MAX_PARSER_NESTING: usize = 2048;
/// Parsing and evaluation recurse; debug builds use the most stack.
const STACK_BYTES: usize = 512 * 1024 * 1024;
const EXTENSIONS: &[&str] = &[
    "ascii_identifiers",
    "auto_identifiers",
    "citations",
    "east_asian_line_breaks",
    "gfm_auto_identifiers",
    "smart",
];

pub struct TypstReader;

fn normalize_source(
    text: &str,
    tab_stop: usize,
    preserve_tabs: bool,
) -> Result<String, FormatError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut output = String::with_capacity(text.len());
    let mut column = 0;
    for ch in text.chars() {
        match ch {
            '\r' => continue,
            '\t' if preserve_tabs => output.push(ch),
            '\t' => {
                let width = tab_stop - column % tab_stop;
                if width > MAX_SOURCE_BYTES.saturating_sub(output.len()) {
                    return Err(FormatError::new(
                        "typst",
                        "normalized input exceeds the 1 MiB reader limit",
                    ));
                }
                output.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                output.push(ch);
                column = 0;
            }
            _ => {
                output.push(ch);
                column += 1;
            }
        }
        if output.len() > MAX_SOURCE_BYTES {
            return Err(FormatError::new(
                "typst",
                "normalized input exceeds the 1 MiB reader limit",
            ));
        }
    }
    Ok(output)
}

impl Reader for TypstReader {
    fn supports_extension(&self, name: &str) -> bool {
        EXTENSIONS.contains(&name)
    }

    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let text = std::str::from_utf8(source).map_err(|error| {
            FormatError::new("typst", format!("input is not valid UTF-8: {error}"))
        })?;
        if text.len() > MAX_SOURCE_BYTES {
            return Err(FormatError::new(
                "typst",
                "input exceeds the 1 MiB reader limit",
            ));
        }
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(FormatError::new(
                "typst",
                "tab stop must be greater than zero",
            ));
        }
        let normalized = normalize_source(text, tab_stop, options.preserve_tabs)?;
        check_nesting(&normalized).map_err(|error| FormatError::new("typst", error))?;
        let mut identifier_options = IdentifierOptions::default();
        for extension in &options.extensions {
            if !EXTENSIONS.contains(&extension.name.as_str()) {
                return Err(FormatError::new(
                    "typst",
                    format!("unknown extension {:?}", extension.name),
                ));
            }
            match extension.name.as_str() {
                "auto_identifiers" => identifier_options.auto = extension.enabled,
                "gfm_auto_identifiers" => identifier_options.gfm = extension.enabled,
                "ascii_identifiers" => identifier_options.ascii = extension.enabled,
                _ => {}
            }
        }
        let document = std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("typst-reader".into())
                .stack_size(STACK_BYTES)
                .spawn_scoped(scope, || convert(&normalized, identifier_options, context))
                .map_err(|error| Failure(format!("could not start the reader: {error}")))?
                .join()
                .map_err(|_| Failure("internal error: the reader panicked".to_owned()))?
        })
        .map_err(|Failure(message)| FormatError::new("typst", message))?;
        if let Some(diagnostic) = context.validate_document(&document).first() {
            return Err(FormatError::new("typst", diagnostic.message.clone()));
        }
        Ok(document)
    }
}

fn convert(
    source: &str,
    identifier_options: IdentifierOptions,
    context: &mut ConversionContext,
) -> Result<Document, Failure> {
    // Documents end with a paragraph break.
    let root = typst_syntax::parse(&format!("{source}\n\n"));
    if let Some(error) = root.errors().first() {
        return Err(Failure(format!("malformed Typst input: {}", error.message)));
    }
    check_tree_limits(&root).map_err(Failure)?;
    let Some(markup) = ast::Markup::from_untyped(&root) else {
        return Err(Failure("parser did not produce a markup root".to_owned()));
    };
    let mut evaluator = Evaluator::new();
    let content = evaluator.document(markup)?;
    let mut labels = BTreeSet::new();
    collect_labels(&content, &mut labels);
    let mut converter = Converter {
        evaluator,
        context,
        identifier_options,
        identifiers: IdentifierRegistry::default(),
        labels,
        metadata: BTreeMap::new(),
        trims: true,
        media: MediaStore::default(),
        media_references: Vec::new(),
    };
    converter.document_metadata()?;
    let blocks = converter.blocks(&content)?;
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        metadata: converter.metadata,
        blocks,
        media: converter.media,
        media_references: converter.media_references,
        ..Document::empty()
    })
}

/// Names of the labels that references can point to.
fn collect_labels(content: &value::Content, labels: &mut BTreeSet<String>) {
    for node in content.iter() {
        match node {
            value::Node::Text(_) | value::Node::Raw(_) => {}
            value::Node::Label(label) => {
                labels.insert(label.to_string());
            }
            value::Node::Element(element) => {
                for field in element.fields().values() {
                    collect_value_labels(field, labels);
                }
            }
        }
    }
}

fn collect_value_labels(value: &value::Value, labels: &mut BTreeSet<String>) {
    match value {
        value::Value::Content(content) => collect_labels(content, labels),
        value::Value::Array(items) => {
            for item in items.iter() {
                collect_value_labels(item, labels);
            }
        }
        _ => {}
    }
}

/// Reject source that nests too deeply for the parser, which is recursive and
/// takes quadratic time on nested list markers. This only looks at brackets
/// and markup characters, so its limit is far above what documents use.
fn check_nesting(source: &str) -> Result<(), String> {
    let mut open: Vec<u8> = Vec::new();
    let mut previous = b'\n';
    let mut markers = 0usize;
    let bytes = source.as_bytes();
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        index += 1;
        match byte {
            b'\\' => index += 1,
            b'(' | b'[' | b'{' => open.push(byte),
            b')' | b']' | b'}' => {
                let partner = match byte {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                if let Some(position) = open.iter().rposition(|open| *open == partner) {
                    open.truncate(position);
                }
            }
            b'$' if previous == b'#' => open.push(byte),
            b'*' | b'_' | b'$' if open.last() == Some(&byte) => {
                open.pop();
            }
            b'*' | b'_' | b'$' => open.push(byte),
            b'\n' => {
                markers = 0;
                if previous == b'\n' {
                    while matches!(open.last(), Some(b'*' | b'_')) {
                        open.pop();
                    }
                }
            }
            b' ' if matches!(previous, b'-' | b'+' | b'/' | b'.' | b'=') => markers += 1,
            _ => {}
        }
        if open.len() > MAX_PARSER_NESTING || markers > MAX_PARSER_NESTING {
            return Err("syntax nesting exceeds the 512-level reader limit".to_owned());
        }
        previous = byte;
    }
    Ok(())
}

fn check_tree_limits(root: &SyntaxNode) -> Result<(), String> {
    let mut stack = vec![(root, 0usize)];
    let mut count = 0usize;
    while let Some((node, depth)) = stack.pop() {
        count += 1;
        if count > MAX_NODES {
            return Err("syntax tree exceeds the 2000000-node reader limit".to_owned());
        }
        if depth > MAX_DEPTH {
            return Err("syntax nesting exceeds the 512-level reader limit".to_owned());
        }
        stack.extend(node.children().map(|child| (child, depth + 1)));
    }
    Ok(())
}
