//! Pure, ordered document transformations shared by format adapters.

use folio_core::model::{Block, Caption, Document, Inline};
use std::collections::HashSet;

/// Identifier generation settings applied by a reader or writer profile.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IdentifierOptions {
    pub enabled: bool,
    pub ascii_only: bool,
}

/// Assign generated IDs to headers while preserving explicit IDs.
///
/// IDs are allocated in document order, including headers nested in notes,
/// lists, figures, and table cells, so all downstream writers see one stable
/// identity map rather than generating IDs independently.
pub fn assign_header_ids(document: &Document, options: IdentifierOptions) -> Document {
    let mut output = document.clone();
    let mut used = HashSet::<String>::new();
    assign_blocks(&mut output.blocks, options, &mut used);
    output
}

fn assign_blocks(blocks: &mut [Block], options: IdentifierOptions, used: &mut HashSet<String>) {
    for block in blocks {
        match block {
            Block::Header(_, attr, inlines) => {
                if !attr.identifier.is_empty() {
                    used.insert(attr.identifier.clone());
                } else if options.enabled {
                    let mut label = String::new();
                    inline_text(inlines, &mut label);
                    let base = slug(&label, options.ascii_only);
                    if !base.is_empty() {
                        attr.identifier = unique_identifier(&base, used);
                    }
                }
                assign_inlines(inlines, options, used);
            }
            Block::Plain(inlines) | Block::Para(inlines) => assign_inlines(inlines, options, used),
            Block::LineBlock(lines) => {
                for line in lines {
                    assign_inlines(line, options, used);
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                assign_blocks(children, options, used);
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    assign_blocks(item, options, used);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    assign_inlines(term, options, used);
                    for definition in definitions {
                        assign_blocks(definition, options, used);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                assign_caption(caption, options, used);
                assign_blocks(content, options, used);
            }
            Block::Table(table) => {
                assign_caption(&mut table.caption, options, used);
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
                        assign_blocks(&mut cell.blocks, options, used);
                    }
                }
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}

fn assign_caption(caption: &mut Caption, options: IdentifierOptions, used: &mut HashSet<String>) {
    if let Some(short) = &mut caption.short {
        assign_inlines(short, options, used);
    }
    assign_blocks(&mut caption.long, options, used);
}

fn assign_inlines(inlines: &mut [Inline], options: IdentifierOptions, used: &mut HashSet<String>) {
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
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _) => assign_inlines(children, options, used),
            Inline::Cite(citations, children) => {
                assign_inlines(children, options, used);
                for citation in citations {
                    assign_inlines(&mut citation.prefix, options, used);
                    assign_inlines(&mut citation.suffix, options, used);
                }
            }
            Inline::Note(blocks) => assign_blocks(blocks, options, used),
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}

fn inline_text(inlines: &[Inline], output: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                output.push_str(text);
            }
            Inline::Space => output.push(' '),
            Inline::SoftBreak | Inline::LineBreak => output.push('\n'),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Cite(_, children) => inline_text(children, output),
            Inline::RawInline(_, text) => output.push_str(text),
            Inline::Note(_) => {}
        }
    }
}

fn unique_identifier(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }

    let mut suffix = 1usize;
    loop {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn slug(label: &str, ascii_only: bool) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;
    for character in label.chars() {
        if ascii_only && !character.is_ascii() {
            continue;
        }
        if character.is_alphanumeric() || character == '_' || character == '.' {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            slug.extend(character.to_lowercase());
            pending_dash = false;
        } else if character.is_whitespace() || character == '-' {
            pending_dash = true;
        }
    }
    slug
}

#[cfg(test)]
mod tests {
    use super::{IdentifierOptions, assign_header_ids};
    use folio_core::model::{Attr, Block, Document, Inline};

    #[test]
    fn generated_header_ids_are_ordered_nested_unicode_and_non_mutating() {
        let mut document = Document::empty();
        document.blocks.extend([
            Block::Header(1, Attr::empty(), vec![Inline::Str("Repeated".into())]),
            Block::Header(
                1,
                Attr {
                    identifier: "repeated".into(),
                    ..Attr::empty()
                },
                vec![Inline::Str("Explicit duplicate".into())],
            ),
            Block::Header(1, Attr::empty(), vec![Inline::Str("Repeated".into())]),
            Block::Header(1, Attr::empty(), vec![Inline::Str("Crème brûlée".into())]),
            Block::Div(
                Attr::empty(),
                vec![Block::Header(
                    2,
                    Attr::empty(),
                    vec![Inline::Str("Nested section".into())],
                )],
            ),
        ]);

        let transformed = assign_header_ids(
            &document,
            IdentifierOptions {
                enabled: true,
                ascii_only: false,
            },
        );
        let ids = transformed
            .blocks
            .iter()
            .map(|block| match block {
                Block::Header(_, attr, _) => attr.identifier.as_str(),
                Block::Div(_, children) => match &children[0] {
                    Block::Header(_, attr, _) => attr.identifier.as_str(),
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            [
                "repeated",
                "repeated",
                "repeated-1",
                "crème-brûlée",
                "nested-section"
            ]
        );
        assert!(
            matches!(&document.blocks[0], Block::Header(_, attr, _) if attr.identifier.is_empty())
        );
    }

    #[test]
    fn generated_ids_skip_suffixes_reserved_by_explicit_ids() {
        let document = Document {
            blocks: vec![
                Block::Header(
                    1,
                    Attr {
                        identifier: "topic-1".into(),
                        ..Attr::empty()
                    },
                    vec![Inline::Str("Authored".into())],
                ),
                Block::Header(1, Attr::empty(), vec![Inline::Str("Topic".into())]),
                Block::Header(1, Attr::empty(), vec![Inline::Str("Topic".into())]),
            ],
            ..Document::empty()
        };

        let transformed = assign_header_ids(
            &document,
            IdentifierOptions {
                enabled: true,
                ascii_only: false,
            },
        );
        let ids = transformed
            .blocks
            .iter()
            .map(|block| match block {
                Block::Header(_, attr, _) => attr.identifier.as_str(),
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();
        assert_eq!(ids, ["topic-1", "topic", "topic-2"]);
    }

    #[test]
    fn disabled_identifier_generation_preserves_only_explicit_ids() {
        let document = Document {
            blocks: vec![
                Block::Header(1, Attr::empty(), vec![Inline::Str("No ID".into())]),
                Block::Header(
                    1,
                    Attr {
                        identifier: "authored".into(),
                        ..Attr::empty()
                    },
                    vec![Inline::Str("Authored".into())],
                ),
            ],
            ..Document::empty()
        };
        let output = assign_header_ids(&document, IdentifierOptions::default());
        assert!(
            matches!(&output.blocks[0], Block::Header(_, attr, _) if attr.identifier.is_empty())
        );
        assert!(
            matches!(&output.blocks[1], Block::Header(_, attr, _) if attr.identifier == "authored")
        );
    }
}
