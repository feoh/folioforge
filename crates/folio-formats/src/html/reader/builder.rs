//! Inline sequences that merge the way the reference's builder does.

use folio_core::model::Inline;

#[derive(Clone, Debug, Default)]
pub(super) struct Inlines(Vec<Inline>);

impl Inlines {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn into_vec(mut self) -> Vec<Inline> {
        // Most lists are short, and a grown one has room for four.
        self.0.shrink_to_fit();
        self.0
    }

    pub fn push(&mut self, inline: Inline) {
        let Some(last) = self.0.last_mut() else {
            self.0.push(inline);
            return;
        };
        match (last, inline) {
            (Inline::Str(last), Inline::Str(text)) => last.push_str(&text),
            (Inline::Emph(last), Inline::Emph(children))
            | (Inline::Underline(last), Inline::Underline(children))
            | (Inline::Strong(last), Inline::Strong(children))
            | (Inline::Strikeout(last), Inline::Strikeout(children))
            | (Inline::Superscript(last), Inline::Superscript(children))
            | (Inline::Subscript(last), Inline::Subscript(children)) => last.extend(children),
            (Inline::Space | Inline::SoftBreak | Inline::LineBreak, Inline::Space)
            | (Inline::SoftBreak | Inline::LineBreak, Inline::SoftBreak) => {}
            (last @ Inline::Space, breaking @ (Inline::SoftBreak | Inline::LineBreak))
            | (last @ Inline::SoftBreak, breaking @ Inline::LineBreak) => *last = breaking,
            (_, inline) => self.0.push(inline),
        }
    }

    pub fn append(&mut self, inlines: impl IntoIterator<Item = Inline>) {
        for inline in inlines {
            self.push(inline);
        }
    }

    /// Append text, turning white space into breakable spaces.
    pub fn push_text(&mut self, text: &str) {
        let mut rest = text;
        while !rest.is_empty() {
            let end = rest.find(is_space).unwrap_or(rest.len());
            if end > 0 {
                self.push(Inline::Str(rest[..end].to_owned()));
                rest = &rest[end..];
                continue;
            }
            let end = rest
                .find(|character| !is_space(character))
                .unwrap_or(rest.len());
            let breaks = rest[..end].contains(['\n', '\r']);
            self.push(if breaks {
                Inline::SoftBreak
            } else {
                Inline::Space
            });
            rest = &rest[end..];
        }
    }

    /// Split off surrounding spaces: before, content and after.
    pub fn extract_spaces(mut self) -> (Option<Inline>, Vec<Inline>, Option<Inline>) {
        let is_break =
            |inline: Option<&Inline>| matches!(inline, Some(Inline::Space | Inline::SoftBreak));
        let before = is_break(self.0.first()).then(|| self.0.remove(0));
        if self.0.is_empty() {
            let after = before.clone();
            return (before, self.0, after);
        }
        let after = if is_break(self.0.last()) {
            self.0.pop()
        } else {
            None
        };
        (before, self.into_vec(), after)
    }

    pub fn trimmed(self) -> Vec<Inline> {
        self.extract_spaces().1
    }
}

pub(super) fn is_space(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}')
}
