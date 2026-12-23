//! Math kept as TeX source with the document's macros applied.
use super::parser::{Parsed, Parser};
use super::tokens::{Kind, Token};
use folio_core::model::{Inline, MathType};

/// How the content of a math environment is presented.
enum Shape {
    /// The environment itself stays part of the formula.
    Whole,
    Content,
    Aligned,
    Inline,
}

fn shape(name: &str) -> Option<Shape> {
    Some(match name.strip_suffix('*').unwrap_or(name) {
        "align" | "alignat" | "eqnarray" | "equation" | "flalign" | "gather" | "multline" => {
            Shape::Whole
        }
        "dmath" => Shape::Content,
        "dgroup" => Shape::Aligned,
        _ => match name {
            "displaymath" | "subequations" => Shape::Content,
            "darray" => Shape::Aligned,
            "math" => Shape::Inline,
            _ => return None,
        },
    })
}

pub(super) fn is_math_environment(name: &str) -> bool {
    shape(name).is_some()
}

fn formula(display: bool, source: impl Into<String>) -> Inline {
    Inline::Math(
        if display {
            MathType::DisplayMath
        } else {
            MathType::InlineMath
        },
        source.into(),
    )
}

impl Parser<'_> {
    pub(super) fn math(&self, display: bool, tokens: &[Token]) -> Inline {
        formula(display, self.math_source(tokens).trim())
    }

    /// The source of the tokens. A macro body that ends in a control word
    /// stays separate from a letter that follows the call.
    fn math_source(&self, tokens: &[Token]) -> String {
        let mut source = String::new();
        let mut after_word = false;
        for token in tokens {
            let text = token.text(&self.text);
            if after_word && text.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
                source.push(' ');
            }
            source.push_str(text);
            after_word = token.kind == Kind::Control
                && text.len() > 1
                && text[1..].bytes().all(|byte| byte.is_ascii_alphabetic());
        }
        source
    }

    pub(super) fn dollar_math(&mut self) -> Parsed<Inline> {
        self.expect('$')?;
        if !self.peek_is('$')? {
            let tokens = self.math_until(|parser| parser.accept('$'))?;
            return Ok(self.math(false, &tokens));
        }
        self.next_raw()?;
        let display = self.attempt(|parser| {
            parser.math_until(|parser| Ok(parser.accept('$')? && parser.accept('$')?))
        })?;
        Ok(match display {
            Some(tokens) => self.math(true, &tokens),
            None => formula(false, ""),
        })
    }

    pub(super) fn delimited_math(&mut self, display: bool) -> Parsed<Inline> {
        let end = if display { "]" } else { ")" };
        let tokens = self.math_until(|parser| parser.accept_name(end))?;
        Ok(self.math(display, &tokens))
    }

    /// Tokens up to `end` outside braces. `end` consumes the delimiter.
    fn math_until(&mut self, mut end: impl FnMut(&mut Self) -> Parsed<bool>) -> Parsed<Vec<Token>> {
        let mut depth = 0usize;
        let mut tokens = Vec::new();
        loop {
            if depth == 0 && end(self)? {
                return Ok(tokens);
            }
            let Some(token) = self.next()? else {
                return self.unexpected();
            };
            if token.is(&self.text, '{') {
                depth += 1;
            } else if token.is(&self.text, '}') {
                let Some(outer) = depth.checked_sub(1) else {
                    return self.unexpected();
                };
                depth = outer;
            }
            tokens.push(token);
        }
    }

    /// A math environment at the front of the input, if there is one.
    pub(super) fn math_environment(&mut self) -> Parsed<Option<Inline>> {
        let position = self.save();
        self.next_raw()?;
        let name = self.group_text()?;
        let Some(shape) = shape(&name) else {
            self.restore(position);
            return Ok(None);
        };
        let tokens = self.environment_tokens(&name)?;
        let source = self.math_source(&tokens);
        let source = source.trim();
        Ok(Some(match shape {
            Shape::Whole => formula(
                true,
                format!("\\begin{{{name}}}\n{source}\n\\end{{{name}}}"),
            ),
            Shape::Content => formula(true, source),
            Shape::Aligned => formula(
                true,
                format!("\\begin{{aligned}}\n{source}\n\\end{{aligned}}"),
            ),
            Shape::Inline => formula(false, source),
        }))
    }

    /// The expanded tokens of an environment up to its `\end`, which is
    /// consumed.
    pub(super) fn environment_tokens(&mut self, name: &str) -> Parsed<Vec<Token>> {
        self.tokens_to_end(name, true)
    }

    /// The tokens up to `\end{name}`, or up to the one that closes the
    /// environment if `nests`.
    pub(super) fn tokens_to_end(&mut self, name: &str, nests: bool) -> Parsed<Vec<Token>> {
        let mut depth = 0usize;
        let mut tokens = Vec::new();
        loop {
            if self.extensions.macros && super::macros::is_definition(&self.peek_name()?) {
                let definition = self.attempt(|parser| parser.recorded_tokens(Self::definition))?;
                if let Some(((), definition)) = definition {
                    tokens.extend(definition);
                    continue;
                }
            }
            let Some(token) = self.next()? else {
                return self.unexpected();
            };
            let command = self.name(token).to_owned();
            if command == "begin" || command == "end" {
                let begins = command == "begin";
                let position = self.save();
                let same = self
                    .attempt(Self::group_text)?
                    .is_some_and(|other| other == name);
                if same && !begins && depth == 0 {
                    return Ok(tokens);
                }
                if same && nests {
                    depth = if begins { depth + 1 } else { depth - 1 };
                }
                self.restore(position);
            }
            let verbatim = match command.as_str() {
                "url" | "href" | "nolinkurl" => true,
                "verb" | "Verb" | "lstinline" => !self.text[token.end()..].starts_with('{'),
                _ => false,
            };
            tokens.push(token);
            if verbatim {
                let code = self.attempt(|parser| {
                    parser.recorded_tokens(|parser| {
                        parser.option_tokens()?;
                        parser.delimited_code()
                    })
                })?;
                tokens.extend(code.into_iter().flat_map(|(_, code)| code));
            }
        }
    }
}
