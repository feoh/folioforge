//! Text output with collapsing line breaks.
//!
//! Adapters ask for a space, a line end or a blank line; the request is only
//! written once more text follows, so neighbouring requests never add up and
//! nothing is left dangling at a boundary.

use crate::layout::{Doc, Node, holds_line, text};

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
enum Gap {
    #[default]
    None,
    Space,
    Line,
    Blank,
}

/// A place in the output; see [`Layout::chomp`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Mark {
    length: usize,
    gap: Gap,
}

#[derive(Debug, Default)]
pub(crate) struct Layout {
    output: String,
    /// Where the output has a space at which a line can be broken.
    spaces: Vec<usize>,
    /// Spaces are text: no line is broken at them.
    pub(crate) keeps_lines: bool,
    /// Whether the space of the gap was requested as text.
    gap_keeps_line: bool,
    gap: Gap,
    /// The first text followed a requested line end.
    starts_with_break: bool,
    /// Drop the breaks and spaces requested before the next text.
    at_opening: bool,
    /// Where the text last opened starts, which is laid out by itself.
    opening: usize,
}

impl Layout {
    /// Literal text, including any line ends it contains.
    pub(crate) fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.output.is_empty() {
            self.starts_with_break = self.gap >= Gap::Line;
        }
        if std::mem::take(&mut self.at_opening) {
            self.gap = Gap::None;
        }
        match std::mem::take(&mut self.gap) {
            Gap::None => {}
            Gap::Space => {
                // A space before a line end, also one in the text, goes away.
                let ends_line = self.output.ends_with('\n') || text.starts_with('\n');
                if !ends_line && !self.line_is_empty() {
                    if !self.gap_keeps_line {
                        self.spaces.push(self.output.len());
                    }
                    self.output.push(' ');
                }
            }
            Gap::Line => self.end_with_newlines(1),
            Gap::Blank => {
                // The blank line takes in the last line end of the text.
                let only_line_ends = self.output[self.opening..]
                    .bytes()
                    .all(|byte| byte == b'\n');
                if only_line_ends || self.output.ends_with("\n\n\n") {
                    self.output.pop();
                }
                if !only_line_ends {
                    self.end_with_newlines(2);
                }
            }
        }
        self.output.push_str(text);
    }

    /// The text of another output, without the breaks after it.
    pub(crate) fn append(&mut self, mut other: Self) {
        other.chomp(Mark::default());
        self.text(&other.output);
        let start = self.output.len() - other.output.len();
        let spaces = other.spaces.iter().map(|place| start + place);
        self.spaces.extend(spaces);
    }

    /// Whether the last line has no text that keeps a space after it.
    fn line_is_empty(&self) -> bool {
        self.output
            .chars()
            .rev()
            .take_while(|character| *character != '\n')
            .all(|character| !holds_line(character.encode_utf8(&mut [0; 4])))
    }

    pub(crate) fn space(&mut self) {
        if self.gap == Gap::None {
            self.gap_keeps_line = self.keeps_lines;
        }
        self.gap = self.gap.max(Gap::Space);
    }

    pub(crate) fn line(&mut self) {
        self.gap = self.gap.max(Gap::Line);
    }

    pub(crate) fn blank(&mut self) {
        self.gap = Gap::Blank;
    }

    /// Whether a blank line was requested after some text.
    pub(crate) fn ends_in_blank_line(&self) -> bool {
        self.gap == Gap::Blank && !self.at_opening && !self.output.is_empty()
    }

    /// The current place, for a later [`Self::chomp`].
    pub(crate) fn mark(&self) -> Mark {
        Mark {
            length: self.output.len(),
            gap: self.gap,
        }
    }

    /// Like [`Self::mark`]; breaks and spaces before the next text are dropped.
    pub(crate) fn open(&mut self) -> Mark {
        self.at_opening = true;
        self.opening = self.output.len();
        self.mark()
    }

    pub(crate) fn has_text_since(&self, mark: Mark) -> bool {
        self.output.len() > mark.length
    }

    /// Drop the breaks requested and the line ends written after the last text
    /// since `mark`.
    pub(crate) fn chomp(&mut self, mark: Mark) {
        if !self.has_text_since(mark) {
            self.gap = mark.gap;
            return;
        }
        self.gap = Gap::None;
        while self.has_text_since(mark) && self.output.ends_with('\n') {
            self.output.pop();
        }
    }

    /// Forget the breaks requested since `mark` if no text was written.
    pub(crate) fn drop_leading_breaks(&mut self, mark: Mark) {
        if !self.has_text_since(mark) {
            self.gap = mark.gap;
        }
    }

    pub(crate) fn starts_with_break(&self) -> bool {
        self.starts_with_break
    }

    /// The output with a line end requested after the last text.
    pub(crate) fn finish_line(mut self) -> String {
        if self.gap >= Gap::Line {
            self.end_with_newlines(1);
        }
        self.output
    }

    /// The output with a space requested after the last text.
    pub(crate) fn finish_inlines(self) -> Doc {
        let has_space = self.gap == Gap::Space && !self.output.is_empty();
        let mut output = self.finish_doc();
        if has_space {
            output.push(" ");
        }
        output
    }

    /// The output as a document that can be broken at its spaces.
    pub(crate) fn finish_doc(mut self) -> Doc {
        self.chomp(Mark::default());
        self.finish_raw_doc()
    }

    /// Like [`Self::finish_doc`], with the line ends that the last text wrote.
    pub(crate) fn finish_raw_doc(self) -> Doc {
        let mut doc = Doc::default();
        let mut start = 0;
        for place in self.spaces {
            doc.push(text(&self.output[start..place]));
            // A break would go after text that does not count as the start of
            // the line.
            let line = self.output[..place].rsplit('\n').next();
            if line.is_some_and(holds_line) {
                doc.push(Node::Space);
            } else {
                doc.push(" ");
            }
            start = place + 1;
        }
        doc.push(text(&self.output[start..]));
        doc
    }

    /// The output with the line ends that the last text wrote.
    pub(crate) fn finish_raw(self) -> String {
        self.output
    }

    fn end_with_newlines(&mut self, count: usize) {
        if self.output.is_empty() {
            return;
        }
        let present = self
            .output
            .bytes()
            .rev()
            .take(count)
            .take_while(|byte| *byte == b'\n')
            .count();
        for _ in present..count {
            self.output.push('\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Layout;

    #[test]
    fn breaks_collapse_and_vanish_at_the_edges() {
        let mut layout = Layout::default();
        layout.blank();
        layout.text("a");
        layout.space();
        layout.line();
        layout.blank();
        layout.line();
        layout.text("b");
        layout.space();
        layout.space();
        layout.text("c\n");
        layout.space();
        layout.text("d");
        layout.blank();
        assert_eq!(layout.finish_doc().render(None), "a\n\nb c\nd");
    }

    #[test]
    fn a_space_after_only_format_characters_goes_away() {
        let mut layout = Layout::default();
        layout.text("\u{ad}");
        layout.space();
        layout.text("b\n\u{200b}");
        layout.space();
        layout.text("\u{301}");
        layout.space();
        layout.text("c");
        assert_eq!(
            layout.finish_doc().render(None),
            "\u{ad}b\n\u{200b}\u{301} c"
        );
    }

    #[test]
    fn only_requested_spaces_can_break() {
        let mut inner = Layout::default();
        inner.text("c d");
        inner.space();
        inner.text("e");
        inner.blank();
        let mut layout = Layout::default();
        layout.text("a b");
        layout.space();
        layout.append(inner);
        assert_eq!(layout.finish_doc().render(Some(1)), "a b\nc d\ne");
    }

    #[test]
    fn a_blank_line_takes_in_only_line_ends_that_open_a_text() {
        let mut layout = Layout::default();
        layout.text("x<");
        layout.open();
        layout.text("\n\n");
        layout.blank();
        layout.text("y>");
        assert_eq!(layout.finish_doc().render(None), "x<\ny>");
    }

    #[test]
    fn chomp_keeps_text_before_its_start() {
        let mut layout = Layout::default();
        layout.text("x\n");
        let start = layout.mark();
        layout.text("y\n\n");
        layout.blank();
        layout.chomp(start);
        layout.text("z");
        layout.space();
        let empty = layout.mark();
        layout.blank();
        layout.chomp(empty);
        layout.text("w");
        assert_eq!(layout.finish_doc().render(None), "x\nyz w");
    }
}
