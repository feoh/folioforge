//! The work and memory that formatting the citations of one document may take.

use super::markup::has_markup;
use super::style::Format;
use folio_core::model::{Citation, Inline};
use std::cell::Cell;

/// Units of work for one run, a few seconds' worth. 3,000 references cited
/// three times each in a long note style need less than a fifth of it, and
/// documents that need two thirds of it exceed the limit on document nodes.
const WORK: u64 = 20_000_000_000;
/// Units held at any one time, about ten times what those references need. A
/// unit is a byte, but text counts several times over because the writers copy
/// it again.
const HELD: u64 = 1 << 30;

/// Units for an inline apart from its text.
const INLINE: u64 = size_of::<Inline>() as u64;
/// Units for a byte of text.
const TEXT: u64 = 8;
/// Units of work for reading a byte of text that has markup in it.
const MARKUP: u64 = 256;
/// Units of work for moving an inline.
const MOVE: u64 = 8;

/// One allowance for a whole run. Everything is charged before it is done, and
/// once the allowance is used up everything renders as empty until
/// [`Budget::check`] turns that into an error.
#[derive(Debug)]
pub(super) struct Budget {
    work_limit: u64,
    held_limit: u64,
    work: Cell<u64>,
    held: Cell<u64>,
    retained: Cell<u64>,
    exhausted: Cell<bool>,
}

impl Default for Budget {
    fn default() -> Self {
        Self::new(WORK, HELD)
    }
}

impl Budget {
    pub(super) fn new(work_limit: u64, held_limit: u64) -> Self {
        Self {
            work_limit,
            held_limit,
            work: Cell::new(0),
            held: Cell::new(0),
            retained: Cell::new(0),
            exhausted: Cell::new(false),
        }
    }

    #[cfg(test)]
    pub(super) fn work(&self) -> u64 {
        self.work.get()
    }

    /// Charge for work that keeps nothing, and tell whether it may be done.
    pub(super) fn spend(&self, units: u64) -> bool {
        self.work.set(self.work.get().saturating_add(units));
        if self.work.get() > self.work_limit {
            self.exhausted.set(true);
        }
        !self.exhausted.get()
    }

    /// Charge for work on `count` things of a size.
    pub(super) fn spend_each(&self, count: usize, units: u64) -> bool {
        self.spend((count as u64).saturating_mul(units))
    }

    /// Charge for something new that stays until [`Budget::release`].
    pub(super) fn hold(&self, units: u64) -> bool {
        self.held.set(self.held.get().saturating_add(units));
        self.charge_memory(units)
    }

    /// Charge for a diagnostic that outlives every rendering scope. Account
    /// for its name in the set and for the warning returned to the caller.
    pub(super) fn retain_diagnostic(&self, name: &str, prefix: &str) -> bool {
        let bytes = (name.len() as u64 * 2 + prefix.len() as u64) * TEXT;
        let storage = 4 * size_of::<String>() as u64;
        let units = bytes + storage;
        self.retained.set(self.retained.get().saturating_add(units));
        self.charge_memory(units)
    }

    fn charge_memory(&self, units: u64) -> bool {
        if self.held.get().saturating_add(self.retained.get()) > self.held_limit {
            self.exhausted.set(true);
        }
        self.spend(units)
    }

    /// The portion that can be released at the end of a rendering scope.
    pub(super) fn held(&self) -> u64 {
        self.held.get()
    }

    /// Of everything held since `before`, only so many units are left.
    pub(super) fn release(&self, before: u64, left: u64) {
        self.held.set(before.saturating_add(left));
    }

    /// Charge for a copy of text.
    pub(super) fn copy(&self, bytes: usize) -> bool {
        self.hold((bytes as u64).saturating_mul(TEXT))
    }

    /// Charge for turning text into inlines.
    pub(super) fn text(&self, text: &str) -> bool {
        self.texts(1, text)
    }

    /// Charge for turning the same text into inlines so many times.
    pub(super) fn texts(&self, count: usize, text: &str) -> bool {
        let bytes = text.len() as u64;
        let spaces = text.bytes().filter(u8::is_ascii_whitespace).count() as u64;
        let markup = if has_markup(text) { MARKUP } else { 0 };
        let count = count as u64;
        self.spend(count.saturating_mul(bytes * markup))
            && self.hold(count.saturating_mul(bytes * TEXT + (2 * spaces + 1) * INLINE))
    }

    /// Charge for a copy of the formatting of an element.
    pub(super) fn format(&self, format: &Format) -> bool {
        let text = format.prefix.len() + format.suffix.len() + format.delimiter.len();
        self.copy(text) && self.hold(size_of::<Format>() as u64)
    }

    /// Charge for a copy of inlines.
    pub(super) fn inlines(&self, inlines: &[Inline]) -> bool {
        self.hold(weight(inlines))
    }

    /// Charge for moving inlines to the end of others, which may merge the
    /// first of them into the last one there.
    pub(super) fn append(&self, inlines: &[Inline]) -> bool {
        let merged = match inlines.first() {
            Some(Inline::Str(text)) => text.len(),
            Some(inline) => super::output::children(inline).map_or(0, Vec::len),
            None => 0,
        };
        self.spend(merged as u64) && self.spend_each(1 + inlines.len(), MOVE)
    }

    pub(super) fn check(&self) -> Result<(), String> {
        if self.exhausted.get() {
            Err(
                "the style is nested too deeply or repeats too much; formatting the \
                 citations of this document takes too much work or memory"
                    .into(),
            )
        } else {
            Ok(())
        }
    }
}

/// Units that inlines take up.
pub(super) fn weight(inlines: &[Inline]) -> u64 {
    let content = |inline: &Inline| match inline {
        Inline::Str(text)
        | Inline::Code(_, text)
        | Inline::Math(_, text)
        | Inline::RawInline(_, text) => text.len() as u64 * TEXT,
        Inline::Link(_, children, target) => {
            (target.url.len() + target.title.len()) as u64 * TEXT + weight(children)
        }
        Inline::Quoted(_, children) | Inline::Image(_, children, _) => weight(children),
        Inline::Cite(citations, children) => {
            let affixes =
                |citation: &Citation| INLINE + weight(&citation.prefix) + weight(&citation.suffix);
            weight(children) + citations.iter().map(affixes).sum::<u64>()
        }
        other => super::output::children(other).map_or(0, |children| weight(children)),
    };
    inlines.iter().map(|inline| INLINE + content(inline)).sum()
}
