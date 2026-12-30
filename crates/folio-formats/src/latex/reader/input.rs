//! The token stream: a stack of slices, so that saving a position to return
//! to and inserting the expansion of a macro are both cheap.
use super::tokens::{Kind, Token};
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct Input {
    tokens: Rc<[Token]>,
    at: usize,
    /// Where the macro is used that `tokens` come from.
    expansion: Option<usize>,
    /// Where the text after the last token counts as being, if not after it in
    /// the source.
    end: Option<usize>,
    /// Where the table cell starts that the tokens come from.
    cell_start: Option<usize>,
    rest: Option<Rc<Frame>>,
}

struct Frame {
    tokens: Rc<[Token]>,
    at: usize,
    expansion: Option<usize>,
    rest: Option<Rc<Frame>>,
}

impl Drop for Frame {
    /// Unlink the chain in a loop: dropping it recursively could exhaust the
    /// stack after many nested expansions.
    fn drop(&mut self) {
        let mut rest = self.rest.take();
        while let Some(mut frame) = rest.and_then(Rc::into_inner) {
            rest = frame.rest.take();
        }
    }
}

impl Input {
    pub(super) fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens: tokens.into(),
            at: 0,
            expansion: None,
            end: None,
            cell_start: None,
            rest: None,
        }
    }

    /// The tokens of a table cell between those of its column. These count as
    /// being where the cell starts and ends.
    pub(super) fn cell(
        around: (Vec<Token>, Vec<Token>),
        tokens: Vec<Token>,
        (start, end): (usize, usize),
    ) -> Self {
        let (before, after) = around;
        let mut input = Self::new(Vec::new());
        if let Some(last) = after.last().or(before.last()) {
            input.end = Some(end + last.end() - last.start());
        }
        input.cell_start = Some(start);
        input.push_expansion(after, Some(end));
        let mut tokens = tokens.into_iter();
        let first: Vec<_> = tokens.next().into_iter().collect();
        input.push(tokens.collect());
        input.push_expansion(first, (!before.is_empty()).then_some(start));
        input.push_expansion(before, Some(start));
        input
    }

    pub(super) fn peek(&mut self) -> Option<Token> {
        while self.at == self.tokens.len() {
            let frame = self.rest.take()?;
            self.tokens = Rc::clone(&frame.tokens);
            self.at = frame.at;
            self.expansion = frame.expansion;
            self.rest.clone_from(&frame.rest);
        }
        Some(self.tokens[self.at])
    }

    pub(super) fn next(&mut self) -> Option<Token> {
        let token = self.peek();
        if token.is_some() {
            self.at += 1;
        }
        token
    }

    /// Where the macro is used that the next token comes from.
    pub(super) fn expansion(&mut self) -> Option<usize> {
        self.peek().and(self.expansion)
    }

    /// Where the text after the last token counts as being, if that is known.
    pub(super) fn end(&self) -> Option<usize> {
        self.end
    }

    pub(super) fn cell_start(&self) -> Option<usize> {
        self.cell_start
    }

    pub(super) fn set_end(&mut self, end: usize) {
        self.end = Some(end);
    }

    /// Whether a control symbol such as `\{` comes after any white space.
    pub(super) fn symbol_follows(mut self, source: &str) -> bool {
        while let Some(token) = self.next() {
            match token.kind {
                Kind::Space | Kind::Newline => {}
                Kind::Control => {
                    return !token
                        .name(source)
                        .starts_with(|ch: char| ch.is_alphabetic());
                }
                _ => return false,
            }
        }
        false
    }

    /// Put tokens in front of the stream.
    pub(super) fn push(&mut self, tokens: Vec<Token>) {
        self.push_expansion(tokens, None);
    }

    /// Put the tokens of a macro in front of the stream, with the place where
    /// it is used.
    pub(super) fn push_expansion(&mut self, tokens: Vec<Token>, expansion: Option<usize>) {
        if tokens.is_empty() {
            return;
        }
        let rest = (self.at < self.tokens.len() || self.rest.is_some()).then(|| {
            if self.at == self.tokens.len()
                && let Some(rest) = &self.rest
            {
                return Rc::clone(rest);
            }
            Rc::new(Frame {
                tokens: Rc::clone(&self.tokens),
                at: self.at,
                expansion: self.expansion,
                rest: self.rest.clone(),
            })
        });
        *self = Self {
            tokens: tokens.into(),
            at: 0,
            expansion,
            end: self.end,
            cell_start: self.cell_start,
            rest,
        };
    }
}
