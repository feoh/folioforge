//! A limit on the grids that readers fill up.
//!
//! Pandoc gives every row of a table as many cells as the widest one, so a
//! small text can ask for any number of them. The parsers that build tables
//! have no way to report an error in common. They ask here before they fill a
//! row or a grid, leave it short when the limit is reached, and the registry
//! turns that into an error.
use std::{
    cell::RefCell,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

thread_local! {
    static CURRENT: RefCell<Option<CellBudget>> = const { RefCell::new(None) };
}

/// Grid cells that the tables of one document may still have, or `None` once
/// they asked for more. Clones share what is left, so that a parser can take
/// the budget to its own thread.
#[derive(Clone, Debug)]
pub(crate) struct CellBudget(Arc<Mutex<Option<usize>>>);

/// Puts the budget of the surrounding reader back.
struct Restore(Option<CellBudget>);

impl Drop for Restore {
    fn drop(&mut self) {
        CURRENT.set(self.0.take());
    }
}

impl CellBudget {
    pub(crate) fn new(cells: usize) -> Self {
        Self(Arc::new(Mutex::new(Some(cells))))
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
        self.left().is_none()
    }

    fn charge(&self, cells: usize) -> bool {
        let mut left = self.left();
        *left = left.and_then(|left| left.checked_sub(cells));
        left.is_some()
    }

    fn left(&self) -> MutexGuard<'_, Option<usize>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Count a grid that is about to be filled, and say whether it may be.
pub(crate) fn may_fill(rows: usize, columns: usize) -> bool {
    CURRENT.with_borrow(|budget| {
        budget
            .as_ref()
            .is_none_or(|budget| budget.charge(rows.saturating_mul(columns)))
    })
}

/// How many cells to give a row that has `given` of its own in a table with
/// this many columns: all of them, or no more than it has at the limit. Only
/// the cells that are added count, since the input holds the others.
pub(crate) fn row_width(given: usize, columns: usize) -> usize {
    if may_fill(1, columns.saturating_sub(given)) {
        columns
    } else {
        given.min(columns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_filled_until_the_budget_is_used_up() {
        let budget = CellBudget::new(20);
        budget.clone().within(|| {
            assert_eq!(row_width(1, 10), 10);
            let elsewhere = CellBudget::current().unwrap();
            std::thread::spawn(move || elsewhere.within(|| assert_eq!(row_width(1, 10), 10)))
                .join()
                .unwrap();
            assert!(!CellBudget::current().unwrap().is_exceeded());
            assert_eq!(row_width(1, 10), 1);
            assert!(!may_fill(1, 1), "the limit stays reached");
        });
        assert!(budget.is_exceeded());
        assert!(CellBudget::current().is_none());
    }
}
