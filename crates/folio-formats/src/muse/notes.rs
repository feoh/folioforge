//! Footnote resolution, Pandoc's deferred `F` evaluation for Muse.
//!
//! A reference `[1]` becomes `Note` when a definition with that marker
//! exists in the final reader state and plain `Str "[1]"` otherwise. Note
//! content is resolved with its own marker removed, so a note that refers to
//! itself (directly or through other notes) keeps the inner marker as text.
use super::builder::{is_barrier, note_ref_marker};
use crate::repetition;
use folio_core::model::{Block, Caption, Inline, MetaValue, Row, Table};
use std::collections::HashMap;

/// Bound resolution even when Muse is called without the registry's byte budget.
const MAX_RESOLVED_NODES: usize = 20_000_000;

/// The notes are used so often that their copies are too large.
#[derive(Debug)]
pub(super) struct TooLarge;

pub(super) struct Notes {
    definitions: HashMap<String, Vec<Block>>,
    removed: Vec<String>,
    remaining_nodes: usize,
}

impl Notes {
    /// Definitions in the order they were added; a later one replaces an
    /// earlier one with the same marker, like `Map.insert`.
    pub(super) fn new(definitions: Vec<(String, Vec<Block>)>) -> Self {
        Self {
            definitions: definitions.into_iter().collect(),
            removed: Vec::new(),
            remaining_nodes: MAX_RESOLVED_NODES,
        }
    }

    fn spend(&mut self, nodes: usize) -> Result<(), TooLarge> {
        self.remaining_nodes = self.remaining_nodes.checked_sub(nodes).ok_or(TooLarge)?;
        Ok(())
    }

    pub(super) fn blocks(&mut self, blocks: Vec<Block>) -> Result<Vec<Block>, TooLarge> {
        self.spend(blocks.len())?;
        blocks.into_iter().map(|block| self.block(block)).collect()
    }

    fn block(&mut self, block: Block) -> Result<Block, TooLarge> {
        Ok(match block {
            Block::Plain(inlines) => Block::Plain(self.inlines(inlines)?),
            Block::Para(inlines) => Block::Para(self.inlines(inlines)?),
            Block::LineBlock(lines) => Block::LineBlock(
                lines
                    .into_iter()
                    .map(|line| self.inlines(line))
                    .collect::<Result<_, _>>()?,
            ),
            Block::BlockQuote(blocks) => Block::BlockQuote(self.blocks(blocks)?),
            Block::OrderedList(attributes, items) => {
                Block::OrderedList(attributes, self.items(items)?)
            }
            Block::BulletList(items) => Block::BulletList(self.items(items)?),
            Block::DefinitionList(entries) => Block::DefinitionList(
                entries
                    .into_iter()
                    .map(|(term, definitions)| Ok((self.inlines(term)?, self.items(definitions)?)))
                    .collect::<Result<_, _>>()?,
            ),
            Block::Header(level, attr, inlines) => {
                Block::Header(level, attr, self.inlines(inlines)?)
            }
            Block::Table(table) => Block::Table(Box::new(self.table(*table)?)),
            Block::Figure(attr, caption, blocks) => {
                Block::Figure(attr, self.caption(caption)?, self.blocks(blocks)?)
            }
            Block::Div(attr, blocks) => Block::Div(attr, self.blocks(blocks)?),
            other @ (Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule) => other,
        })
    }

    fn items(&mut self, items: Vec<Vec<Block>>) -> Result<Vec<Vec<Block>>, TooLarge> {
        items.into_iter().map(|item| self.blocks(item)).collect()
    }

    fn caption(&mut self, caption: Caption) -> Result<Caption, TooLarge> {
        Ok(Caption {
            short: caption.short.map(|short| self.inlines(short)).transpose()?,
            long: self.blocks(caption.long)?,
        })
    }

    fn rows(&mut self, rows: Vec<Row>) -> Result<Vec<Row>, TooLarge> {
        rows.into_iter()
            .map(|mut row| {
                for cell in &mut row.cells {
                    cell.blocks = self.blocks(std::mem::take(&mut cell.blocks))?;
                }
                Ok(row)
            })
            .collect()
    }

    fn table(&mut self, mut table: Table) -> Result<Table, TooLarge> {
        table.caption = self.caption(table.caption)?;
        table.head.rows = self.rows(table.head.rows)?;
        for body in &mut table.bodies {
            body.intermediate_head = self.rows(std::mem::take(&mut body.intermediate_head))?;
            body.body_rows = self.rows(std::mem::take(&mut body.body_rows))?;
        }
        table.foot.rows = self.rows(table.foot.rows)?;
        Ok(table)
    }

    pub(super) fn meta(&mut self, value: MetaValue) -> Result<MetaValue, TooLarge> {
        Ok(match value {
            MetaValue::Inlines(inlines) => MetaValue::Inlines(self.inlines(inlines)?),
            MetaValue::Blocks(blocks) => MetaValue::Blocks(self.blocks(blocks)?),
            MetaValue::List(values) => MetaValue::List(
                values
                    .into_iter()
                    .map(|value| self.meta(value))
                    .collect::<Result<_, _>>()?,
            ),
            MetaValue::Map(values) => MetaValue::Map(
                values
                    .into_iter()
                    .map(|(key, value)| Ok((key, self.meta(value)?)))
                    .collect::<Result<_, _>>()?,
            ),
            other @ (MetaValue::Bool(_) | MetaValue::String(_)) => other,
        })
    }

    pub(super) fn inlines(&mut self, mut inlines: Vec<Inline>) -> Result<Vec<Inline>, TooLarge> {
        self.spend(inlines.len())?;
        // What is kept takes the place of what was read: a paragraph can be as
        // large as the document.
        let mut kept = 0;
        let keep = |inlines: &mut [Inline], kept: &mut usize, inline| {
            inlines[*kept] = inline;
            *kept += 1;
        };
        // Whether the previous source item was a reference that became text,
        // and whether a merge barrier separates the current item from it.
        let mut previous_was_text_reference = false;
        let mut blocked = false;
        for index in 0..inlines.len() {
            let inline = std::mem::replace(&mut inlines[index], Inline::Space);
            if is_barrier(&inline) {
                blocked = true;
                continue;
            }
            if let Some(marker) = note_ref_marker(&inline) {
                let marker = marker.to_owned();
                match self.resolve(&marker)? {
                    Some(note) => {
                        keep(&mut inlines, &mut kept, note);
                        previous_was_text_reference = false;
                    }
                    None => {
                        match inlines[..kept].last_mut() {
                            Some(Inline::Str(text)) if !blocked => text.push_str(&marker),
                            _ => keep(&mut inlines, &mut kept, Inline::Str(marker)),
                        }
                        previous_was_text_reference = true;
                    }
                }
                blocked = false;
                continue;
            }
            let inline = self.inline(inline)?;
            match (&inline, inlines[..kept].last_mut()) {
                (Inline::Str(right), Some(Inline::Str(left)))
                    if previous_was_text_reference && !blocked =>
                {
                    left.push_str(right);
                }
                _ => keep(&mut inlines, &mut kept, inline),
            }
            previous_was_text_reference = false;
            blocked = false;
        }
        inlines.truncate(kept);
        Ok(inlines)
    }

    fn resolve(&mut self, marker: &str) -> Result<Option<Inline>, TooLarge> {
        if self.removed.iter().any(|removed| removed == marker) {
            return Ok(None);
        }
        let Some(content) = self.definitions.get(marker) else {
            return Ok(None);
        };
        let content = repetition::copy(content).ok_or(TooLarge)?;
        self.removed.push(marker.to_owned());
        let resolved = self.blocks(content);
        self.removed.pop();
        Ok(Some(Inline::Note(resolved?)))
    }

    fn inline(&mut self, inline: Inline) -> Result<Inline, TooLarge> {
        Ok(match inline {
            Inline::Emph(children) => Inline::Emph(self.inlines(children)?),
            Inline::Underline(children) => Inline::Underline(self.inlines(children)?),
            Inline::Strong(children) => Inline::Strong(self.inlines(children)?),
            Inline::Strikeout(children) => Inline::Strikeout(self.inlines(children)?),
            Inline::Superscript(children) => Inline::Superscript(self.inlines(children)?),
            Inline::Subscript(children) => Inline::Subscript(self.inlines(children)?),
            Inline::SmallCaps(children) => Inline::SmallCaps(self.inlines(children)?),
            Inline::Quoted(kind, children) => Inline::Quoted(kind, self.inlines(children)?),
            Inline::Cite(citations, children) => Inline::Cite(citations, self.inlines(children)?),
            Inline::Link(attr, children, target) => {
                Inline::Link(attr, self.inlines(children)?, target)
            }
            Inline::Image(attr, children, target) => {
                Inline::Image(attr, self.inlines(children)?, target)
            }
            Inline::Span(attr, children) => Inline::Span(attr, self.inlines(children)?),
            Inline::Note(blocks) => Inline::Note(self.blocks(blocks)?),
            other => other,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::builder::note_ref;
    use super::*;

    fn s(text: &str) -> Inline {
        Inline::Str(text.into())
    }

    #[test]
    fn direct_note_resolution_keeps_its_local_node_limit() {
        assert!(repetition::CopyBudget::current().is_none());
        let mut notes = Notes::new(vec![(
            "[1]".into(),
            vec![Block::Para(vec![s("West quay.")])],
        )]);
        notes.remaining_nodes = 4;
        let use_note = || vec![note_ref("[1]".into())];
        assert!(notes.inlines(use_note()).is_ok());
        assert!(notes.inlines(use_note()).is_err());
    }

    #[test]
    fn missing_and_self_references_stay_text_and_meld() {
        let mut notes = Notes::new(vec![(
            "[1]".into(),
            vec![Block::Para(vec![s("self"), note_ref("[1]".into())])],
        )]);
        let resolved = notes
            .inlines(vec![
                s("a"),
                note_ref("[2]".into()),
                s("b"),
                note_ref("[1]".into()),
            ])
            .unwrap();
        assert_eq!(
            resolved,
            [
                s("a[2]b"),
                Inline::Note(vec![Block::Para(vec![s("self[1]")])])
            ]
        );
    }
}
