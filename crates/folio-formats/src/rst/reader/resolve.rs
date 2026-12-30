//! Placeholder resolution after the whole document has been read.
//!
//! References and substitutions are resolved first, bottom-up over the main
//! document (including the citation list); replaced values are not walked
//! again. Footnote placeholders are replaced afterwards by note bodies whose
//! own placeholders stay unresolved, as in the reference.
use super::{Finding, State, Target, to_key};
use crate::repetition::{self, Weigh};
use folio_core::model::{Attr, Block, Inline};
use std::collections::HashMap;

const REF: &str = "##REF##";
const SUBST: &str = "##SUBST##";
const NOTE: &str = "##NOTE##";

pub(super) fn references(blocks: &mut [Block], state: &mut State<'_>) {
    let mut anonymous = std::mem::take(&mut state.anonymous_keys).into_iter();
    let mut warnings = Vec::new();
    // Notes of these labels are used once each.
    let mut unnamed = HashMap::new();
    for note in &state.notes {
        *unnamed.entry(note.label.as_str()).or_insert(0_usize) += 1;
    }
    walk_blocks(blocks, &mut |inline| {
        let Inline::Link(_, label, target) = inline else {
            return;
        };
        if let Some(raw) = target.url.strip_prefix(SUBST) {
            let name = raw
                .strip_prefix('|')
                .and_then(|inner| inner.strip_suffix('|'))
                .unwrap_or(raw);
            let key = to_key(name);
            *inline = match state.substitutions.get(&key) {
                Some(value) => repetition::copy(value).unwrap_or(Inline::Space),
                None => {
                    warnings.push(not_found(&crate::native::quoted(&key)));
                    Inline::Span(Attr::empty(), std::mem::take(label))
                }
            };
        }
        // What stands for a substitution can be a reference itself.
        let Inline::Link(_, label, target) = inline else {
            return;
        };
        if let Some(raw) = target.url.strip_prefix(REF) {
            let resolved = if raw == "_" {
                match anonymous.next() {
                    Some(key) => follow(state, key, &mut Vec::new()),
                    None => Ok(Target::default()),
                }
            } else {
                lookup(state, &to_key(raw), &mut Vec::new())
            };
            let resolved = resolved.unwrap_or_else(|warning| {
                warnings.push(warning);
                Target::default()
            });
            let label = std::mem::take(label);
            *inline = Inline::Link(
                resolved.attr,
                label,
                folio_core::model::Target {
                    url: resolved.url,
                    title: resolved.title,
                },
            );
        } else if let Some(label) = target.url.strip_prefix(NOTE) {
            match unnamed.get_mut(label) {
                Some(1) if matches!(label, "#" | "*") => {
                    unnamed.remove(label);
                }
                Some(count) => *count -= usize::from(matches!(label, "#" | "*")),
                None => warnings.push(not_found(label)),
            }
        }
    });
    let place = &state.end;
    let warnings = warnings
        .into_iter()
        .map(|warning| Finding::Mistake(format!("{warning} at {place}")));
    state.sources.findings.extend(warnings);
}

fn not_found(name: &str) -> String {
    format!("Reference not found for '{name}'")
}

/// Pandoc's `lookupKey`, following `name_` indirections and stopping at loops.
/// Without a target there is a warning.
fn lookup(state: &State<'_>, key: &str, seen: &mut Vec<String>) -> Result<Target, String> {
    match state.keys.get(key) {
        Some(target) if repetition::may_copy(target.attr.weigh() + target.url.len()) => {
            seen.push(key.to_owned());
            follow(state, target.clone(), seen)
        }
        Some(_) => Ok(Target::default()),
        None => Err(not_found(key)),
    }
}

fn follow(state: &State<'_>, target: Target, seen: &mut Vec<String>) -> Result<Target, String> {
    if target.title.is_empty()
        && target.url.chars().count() > 1
        && let Some(name) = target.url.strip_suffix('_')
    {
        let next = to_key(name);
        if seen.contains(&next) {
            return Err(format!("Circular reference '{next}'"));
        }
        return lookup(state, &next, seen);
    }
    Ok(target)
}

pub(super) fn notes(blocks: &mut [Block], state: &mut State<'_>) {
    let mut notes = std::mem::take(&mut state.notes);
    let findings = &mut state.sources.findings;
    walk_blocks(blocks, &mut |inline| {
        let Inline::Link(_, _, target) = inline else {
            return;
        };
        let Some(label) = target.url.strip_prefix(NOTE) else {
            return;
        };
        let found = notes.iter().position(|note| note.label == label);
        if let Some(index) = found {
            let body = if label == "#" || label == "*" {
                let note = notes.remove(index);
                findings.extend(note.findings);
                note.body
            } else {
                let note = &notes[index];
                findings.extend(repetition::copy(&note.findings).unwrap_or_default());
                repetition::copy(&note.body).unwrap_or_default()
            };
            *inline = Inline::Note(body);
        }
    });
}

pub(crate) fn walk_blocks(blocks: &mut [Block], f: &mut dyn FnMut(&mut Inline)) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                walk_inlines(inlines, f)
            }
            Block::LineBlock(lines) => lines.iter_mut().for_each(|line| walk_inlines(line, f)),
            Block::BlockQuote(children) | Block::Div(_, children) => walk_blocks(children, f),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                items.iter_mut().for_each(|item| walk_blocks(item, f))
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    walk_inlines(term, f);
                    definitions
                        .iter_mut()
                        .for_each(|definition| walk_blocks(definition, f));
                }
            }
            Block::Table(table) => {
                walk_blocks(&mut table.caption.long, f);
                let rows = table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut());
                for row in rows {
                    for cell in &mut row.cells {
                        walk_blocks(&mut cell.blocks, f);
                    }
                }
            }
            Block::Figure(_, caption, children) => {
                walk_blocks(&mut caption.long, f);
                walk_blocks(children, f);
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}

pub(crate) fn walk_inlines(inlines: &mut [Inline], f: &mut dyn FnMut(&mut Inline)) {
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
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => walk_inlines(children, f),
            Inline::Note(blocks) => walk_blocks(blocks, f),
            _ => {}
        }
        f(inline);
    }
}
