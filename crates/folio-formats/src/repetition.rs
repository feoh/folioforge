//! A limit on what readers copy when a definition is used again.
//!
//! A note, a link target or a macro is written once and can be used any number
//! of times, so a small text can ask for any amount of memory. Readers count
//! each copy here before they make it, leave it out when the limit is reached,
//! and the registry turns that into an error.
use crate::table_fill::CellBudget;
use folio_core::model::{Attr, Block, Caption, Inline, MetaValue, Row, Target};
use std::{
    cell::RefCell,
    collections::HashSet,
    mem::size_of,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Base allowance per registered reader call.
const BASE_BYTES: usize = 256 << 20;
/// Bytes that they may take for each byte of the input, so that ordinary
/// references never reach the limit however long the document is.
const BYTES_PER_INPUT_BYTE: usize = 16;

thread_local! {
    static CURRENT: RefCell<Option<CopyBudget>> = const { RefCell::new(None) };
}

/// Bytes that the copies in one reader call may still take, or `None` once
/// they asked for more. Clones share what is left, so that a parser can take the
/// budget to its own thread.
#[derive(Clone, Debug)]
pub(crate) struct CopyBudget(Arc<Mutex<Allowance>>);

#[derive(Debug)]
struct Allowance {
    left: Option<usize>,
    /// Files that were included so far.
    included: HashSet<PathBuf>,
}

/// Puts the budget of the surrounding reader back.
struct Restore(Option<CopyBudget>);

impl Drop for Restore {
    fn drop(&mut self) {
        CURRENT.set(self.0.take());
    }
}

impl CopyBudget {
    pub(crate) fn for_input(bytes: usize) -> Self {
        Self::new(BASE_BYTES.saturating_add(bytes.saturating_mul(BYTES_PER_INPUT_BYTE)))
    }

    pub(crate) fn new(bytes: usize) -> Self {
        Self(Arc::new(Mutex::new(Allowance {
            left: Some(bytes),
            included: HashSet::new(),
        })))
    }

    /// The budget that the reader on this thread works with, if any.
    pub(crate) fn current() -> Option<Self> {
        CURRENT.with_borrow(Clone::clone)
    }

    /// Read with this budget.
    pub(crate) fn within<T>(self, read: impl FnOnce() -> T) -> T {
        let _restore = Restore(CURRENT.replace(Some(self)));
        read()
    }

    pub(crate) fn is_exceeded(&self) -> bool {
        self.allowance().left.is_none()
    }

    fn charge(&self, bytes: usize) -> bool {
        let mut allowance = self.allowance();
        allowance.left = allowance.left.and_then(|left| left.checked_sub(bytes));
        allowance.left.is_some()
    }

    /// Note that a file is read, and say whether it is the first time.
    fn include(&self, path: &Path) -> bool {
        self.allowance().included.insert(path.to_owned())
    }

    fn allowance(&self) -> MutexGuard<'_, Allowance> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The limits of the reader on this thread, for a parser on another one.
#[derive(Clone, Debug)]
pub(crate) struct Budgets {
    cells: Option<CellBudget>,
    copies: Option<CopyBudget>,
}

impl Budgets {
    pub(crate) fn current() -> Self {
        Self {
            cells: CellBudget::current(),
            copies: CopyBudget::current(),
        }
    }

    pub(crate) fn within<T>(self, read: impl FnOnce() -> T) -> T {
        let read = || match self.cells {
            Some(cells) => cells.within(read),
            None => read(),
        };
        match self.copies {
            Some(copies) => copies.within(read),
            None => read(),
        }
    }
}

/// Count this many bytes of copies, and say whether they may be made. Once
/// the answer is no it stays no, so that readers can stop early.
pub(crate) fn may_copy(bytes: usize) -> bool {
    CURRENT.with_borrow(|budget| budget.as_ref().is_none_or(|budget| budget.charge(bytes)))
}

/// A copy of a definition, or nothing at the limit.
pub(crate) fn copy<T: Clone + Weigh>(definition: &T) -> Option<T> {
    // Weighing a large definition again and again takes time as well.
    (may_copy(0) && may_copy(definition.weigh())).then(|| definition.clone())
}

/// Whether text may be inserted once more, to be parsed where it stands.
pub(crate) fn may_insert(text: &str) -> bool {
    may_copy(0) && may_copy(weigh_text(text))
}

/// Whether an included file may be read. The first time is free, since the
/// file is then part of the input.
pub(crate) fn may_include(path: &Path, text: &str) -> bool {
    CURRENT.with_borrow(|budget| {
        budget
            .as_ref()
            .is_none_or(|budget| budget.include(path) || budget.charge(weigh_text(text)))
    })
}

/// About how many bytes text takes once its words are parsed.
pub(crate) fn weigh_text(text: &str) -> usize {
    text.len() + 2 * size_of::<Inline>() * text.split_ascii_whitespace().count()
}

/// About how many bytes a value takes in memory, with everything in it.
pub(crate) trait Weigh {
    fn weigh(&self) -> usize;
}

impl Weigh for String {
    fn weigh(&self) -> usize {
        size_of::<Self>() + self.len()
    }
}

impl<T: Weigh> Weigh for Vec<T> {
    fn weigh(&self) -> usize {
        size_of::<Self>() + self.iter().map(Weigh::weigh).sum::<usize>()
    }
}

impl<T: Weigh> Weigh for Option<T> {
    fn weigh(&self) -> usize {
        self.as_ref().map_or(size_of::<Self>(), Weigh::weigh)
    }
}

impl<A: Weigh, B: Weigh> Weigh for (A, B) {
    fn weigh(&self) -> usize {
        self.0.weigh() + self.1.weigh()
    }
}

impl Weigh for Attr {
    fn weigh(&self) -> usize {
        self.identifier.weigh() + self.classes.weigh() + self.key_values.weigh()
    }
}

impl Weigh for Target {
    fn weigh(&self) -> usize {
        self.url.weigh() + self.title.weigh()
    }
}

impl Weigh for Inline {
    fn weigh(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Str(text) => text.len(),
                Self::Emph(content)
                | Self::Underline(content)
                | Self::Strong(content)
                | Self::Strikeout(content)
                | Self::Superscript(content)
                | Self::Subscript(content)
                | Self::SmallCaps(content)
                | Self::Quoted(_, content) => content.weigh(),
                Self::Cite(citations, content) => {
                    content.weigh()
                        + citations
                            .iter()
                            .map(|citation| {
                                size_of_val(citation)
                                    + citation.id.len()
                                    + citation.prefix.weigh()
                                    + citation.suffix.weigh()
                            })
                            .sum::<usize>()
                }
                Self::Code(attr, text) => attr.weigh() + text.len(),
                Self::Space | Self::SoftBreak | Self::LineBreak => 0,
                Self::Math(_, text) => text.len(),
                Self::RawInline(format, text) => format.len() + text.len(),
                Self::Link(attr, content, target) | Self::Image(attr, content, target) => {
                    attr.weigh() + content.weigh() + target.weigh()
                }
                Self::Note(blocks) => blocks.weigh(),
                Self::Span(attr, content) => attr.weigh() + content.weigh(),
            }
    }
}

impl Weigh for Caption {
    fn weigh(&self) -> usize {
        self.short.weigh() + self.long.weigh()
    }
}

impl Weigh for Row {
    fn weigh(&self) -> usize {
        size_of::<Self>()
            + self.attr.weigh()
            + self
                .cells
                .iter()
                .map(|cell| size_of_val(cell) + cell.attr.weigh() + cell.blocks.weigh())
                .sum::<usize>()
    }
}

impl Weigh for Block {
    fn weigh(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Plain(content) | Self::Para(content) => content.weigh(),
                Self::LineBlock(lines) => lines.weigh(),
                Self::CodeBlock(attr, text) => attr.weigh() + text.len(),
                Self::RawBlock(format, text) => format.len() + text.len(),
                Self::BlockQuote(blocks) => blocks.weigh(),
                Self::OrderedList(_, items) | Self::BulletList(items) => items.weigh(),
                Self::DefinitionList(items) => items.weigh(),
                Self::Header(_, attr, content) => attr.weigh() + content.weigh(),
                Self::HorizontalRule => 0,
                Self::Table(table) => {
                    size_of_val(&**table)
                        + table.attr.weigh()
                        + table.caption.weigh()
                        + size_of_val(&*table.columns)
                        + table.head.rows.weigh()
                        + table.foot.rows.weigh()
                        + table
                            .bodies
                            .iter()
                            .map(|body| body.intermediate_head.weigh() + body.body_rows.weigh())
                            .sum::<usize>()
                }
                Self::Figure(attr, caption, blocks) => {
                    attr.weigh() + caption.weigh() + blocks.weigh()
                }
                Self::Div(attr, blocks) => attr.weigh() + blocks.weigh(),
            }
    }
}

impl Weigh for MetaValue {
    fn weigh(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Map(entries) => entries
                    .iter()
                    .map(|(key, value)| key.weigh() + value.weigh())
                    .sum(),
                Self::List(values) => values.weigh(),
                Self::Bool(_) => 0,
                Self::String(text) => text.len(),
                Self::Inlines(content) => content.weigh(),
                Self::Blocks(content) => content.weigh(),
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_made_until_the_budget_is_used_up() {
        let definition = vec![Inline::Str("a".repeat(1000))];
        let budget = CopyBudget::new(3000);
        budget.clone().within(|| {
            assert!(copy(&definition).is_some());
            assert!(copy(&definition).is_some());
            assert!(!CopyBudget::current().unwrap().is_exceeded());
            assert!(copy(&definition).is_none());
            assert!(!may_copy(1), "the limit stays reached");
        });
        assert!(budget.is_exceeded());
        assert!(CopyBudget::current().is_none());
        assert_eq!(copy(&definition), Some(definition), "no reader, no limit");
    }

    #[test]
    fn a_file_is_free_the_first_time() {
        let budget = CopyBudget::new(1000);
        budget.clone().within(|| {
            let text = "a ".repeat(1000);
            assert!(may_include(Path::new("a"), &text));
            assert!(may_include(Path::new("b"), &text));
            assert!(!budget.is_exceeded());
            assert!(!may_include(Path::new("a"), &text));
        });
        assert!(budget.is_exceeded());
    }

    #[test]
    fn a_panic_puts_the_outer_budget_back() {
        let result = std::panic::catch_unwind(|| {
            CopyBudget::new(1).within(|| panic!("reader failed"));
        });
        assert!(result.is_err());
        assert!(CopyBudget::current().is_none());
    }
}
