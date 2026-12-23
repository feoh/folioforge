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
use typst_syntax::ast::{self, AstNode};
use typst_syntax::{SyntaxKind, SyntaxNode};

pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;
const MAX_NODES: usize = 2_000_000;
const MAX_DEPTH: usize = 512;
/// Unclosed brackets and markup the parser may see.
const MAX_PARSER_NESTING: usize = 2048;
const MAX_CLOSING_ROUNDS: usize = 32;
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
    let root = parse(format!("{source}\n\n")).map_err(Failure)?;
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

/// Parse the markup with the slashes of [`attached_comments`] as text. A new
/// parse can bring up more of them on the same line. If what follows the
/// slashes is no valid markup, they start a comment after all.
fn parse(mut source: String) -> Result<SyntaxNode, String> {
    let mut remaining = source.len().saturating_mul(64) + 4 * MAX_SOURCE_BYTES;
    let mut root = typst_syntax::parse(&source);
    // After fixing one mark, the parser can find more of them on the line.
    for _ in 0..MAX_CLOSING_ROUNDS {
        let ends = comment_ends(&root);
        if ends.is_empty() {
            break;
        }
        let mut separated = String::with_capacity(source.len() + 3 * ends.len());
        let mut end = 0;
        let mut opens_comment = false;
        for start in ends {
            // A comment that begins with the slash of one mark ends with the next.
            if std::mem::take(&mut opens_comment) {
                continue;
            }
            separated.push_str(&source[end..=start]);
            separated.push_str("#[]");
            end = start + 1;
            opens_comment = source[end..].starts_with("/*");
        }
        separated.push_str(&source[end..]);
        source = separated;
        root = typst_syntax::parse(&source);
    }
    loop {
        let comments = attached_comments(&root);
        if comments.is_empty() {
            return Ok(root);
        }
        remaining = remaining
            .checked_sub(source.len())
            .ok_or("a heading or list item has too many double slashes")?;
        let mut escaped = String::with_capacity(source.len() + 2 * comments.len());
        let mut end = 0;
        for (start, length) in comments {
            escaped.push_str(&source[end..start]);
            end = start + length;
            match source[start..end].strip_prefix("/*") {
                Some(comment) => {
                    escaped.push_str(r"\/*");
                    escaped.push_str(comment.strip_suffix('/').unwrap_or(comment));
                    escaped.push_str(r"\/");
                }
                None => {
                    escaped.push_str(r"\/\/");
                    end = start + 2;
                }
            }
        }
        escaped.push_str(&source[end..]);
        source = escaped;
        let parsed = typst_syntax::parse(&source);
        if parsed.erroneous() && !root.erroneous() {
            return Ok(root);
        }
        root = parsed;
    }
}

/// Offsets of `*/` outside comments. The parser takes it for the end of one,
/// but Pandoc lets the star close strong text. Empty content between the two
/// characters has the same effect.
fn comment_ends(root: &SyntaxNode) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut open = vec![(root, 0)];
    while let Some((node, start)) = open.pop() {
        if node.kind() == SyntaxKind::Error && node.text() == "*/" {
            offsets.push(start);
        }
        let mut offset = start;
        for child in node.children() {
            open.push((child, offset));
            offset += child.len();
        }
    }
    offsets.sort_unstable();
    offsets
}

/// Offsets and lengths of the comments that directly follow a word in a
/// heading or a list item, where Pandoc reads them as text.
fn attached_comments(root: &SyntaxNode) -> Vec<(usize, usize)> {
    let is_block = |kind| {
        matches!(
            kind,
            SyntaxKind::Heading
                | SyntaxKind::ListItem
                | SyntaxKind::EnumItem
                | SyntaxKind::TermItem
        )
    };
    let mut offsets = Vec::new();
    let mut open = vec![(root, 0, false)];
    while let Some((node, start, in_block)) = open.pop() {
        let holds_text = in_block && node.kind() == SyntaxKind::Markup;
        let mut offset = start;
        let mut previous = None;
        for child in node.children() {
            // A comment at the end of a block comes after it in the tree.
            let follows_word = previous.is_some_and(|kind| {
                is_block(kind)
                    || holds_text
                        && !matches!(
                            kind,
                            SyntaxKind::Space
                                | SyntaxKind::Parbreak
                                | SyntaxKind::Label
                                | SyntaxKind::LineComment
                                | SyntaxKind::BlockComment
                        )
            });
            let is_comment = child.kind() == SyntaxKind::LineComment
                || child.kind() == SyntaxKind::BlockComment
                    && child.text().ends_with("*/")
                    && !child.text().contains('\n');
            if follows_word && is_comment {
                offsets.push((offset, child.len()));
            }
            previous = Some(child.kind());
            if child.children().len() > 0 {
                open.push((child, offset, is_block(node.kind())));
            }
            offset += child.len();
        }
    }
    offsets.sort_unstable();
    offsets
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
