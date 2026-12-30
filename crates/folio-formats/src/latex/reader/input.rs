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
            rest: None,
        }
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
            rest,
        };
    }
}
