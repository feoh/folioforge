//! Paragraphs, headings and table rows that go on over the elements below them.
//!
//! Pandoc looks for the end of a formula, a snippet, a math environment or the
//! argument of a command in all the text that follows, so what would be a
//! heading, a list or a note there is a part of the object. The places are
//! found before the text is split into notes and sections.

use super::blocks::{
    State, address, block_start, drawer_start, heading, inline_metadata, is_hidden_drawer,
    is_unread, item_lines, keyword, note_start, starts_raw_environment,
};
use super::inlines::{self, Beyond, Notes, Opening};
use super::{MAX_NESTING, steps_for};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};

/// The longest name of an environment whose end is remembered.
const MAX_NAME: usize = 32;

/// The texts that go on over other elements: the addresses where they start
/// and where they end.
#[derive(Default)]
pub(super) struct RunOns(BTreeMap<usize, usize>);

impl RunOns {
    fn insert(&mut self, first: &str, last: &str) {
        let end = last.as_bytes().as_ptr_range().end as usize;
        self.0.insert(first.as_ptr() as usize, end);
    }

    /// The end of the text that this line starts or belongs to.
    pub(super) fn end(&self, line: &str) -> Option<usize> {
        self.span(line).map(|(_, end)| end)
    }

    /// Whether the line continues the text of a line above it.
    pub(super) fn contains(&self, line: &str) -> bool {
        self.span(line)
            .is_some_and(|(start, _)| start < line.as_ptr() as usize)
    }

    fn span(&self, line: &str) -> Option<(usize, usize)> {
        let at = line.as_ptr() as usize;
        let (start, end) = self.0.range(..=at).next_back()?;
        (at <= *end).then_some((*start, *end))
    }
}

/// The text of a file with the places where objects may end.
struct Source<'a> {
    lines: &'a [&'a str],
    chars: Vec<char>,
    /// Where each line starts.
    starts: Vec<usize>,
    ends: HashMap<String, Vec<usize>>,
    /// Where the bracket of each citation closes.
    citation_ends: HashMap<usize, usize>,
    /// How many more objects may be tried. Without any, nothing goes on.
    steps: Cell<usize>,
}

impl<'a> Source<'a> {
    fn new(lines: &'a [&'a str]) -> Self {
        let mut chars = Vec::new();
        let mut starts = Vec::with_capacity(lines.len());
        for line in lines {
            starts.push(chars.len());
            chars.extend(line.chars());
            chars.push('\n');
        }
        let mut ends: HashMap<String, Vec<usize>> = HashMap::new();
        let mut citation_ends = HashMap::new();
        let mut brackets = Vec::new();
        for (at, ch) in chars.iter().enumerate() {
            let rest = &chars[at..];
            if *ch == '[' {
                brackets.push(at);
            } else if *ch == ']'
                && let Some(open) = brackets.pop()
                && chars[open..].starts_with(&['[', 'c', 'i', 't', 'e'])
            {
                citation_ends.insert(open, at);
            }
            let marks: &[&str] = match (ch, rest.get(1)) {
                ('$', Some('$')) => &["$", "$$"],
                ('$', _) => &["$"],
                ('@', Some('@')) => &["@@"],
                ('}', _) => &["}"],
                (']', _) => &["]"],
                ('\\', Some(')')) => &["\\)"],
                ('\\', Some(']')) => &["\\]"],
                _ => &[],
            };
            for mark in marks {
                ends.entry((*mark).to_owned()).or_default().push(at);
            }
            if *ch == '\\' && rest.starts_with(&['\\', 'e', 'n', 'd', '{']) {
                let length = rest.iter().take(MAX_NAME).position(|ch| *ch == '}');
                if let Some(length) = length {
                    let mark = rest[..=length].iter().collect();
                    ends.entry(mark).or_default().push(at);
                }
            }
        }
        Self {
            lines,
            chars,
            starts,
            ends,
            citation_ends,
            steps: Cell::new(steps_for(lines)),
        }
    }

    /// The number of the line that holds this text.
    fn line(&self, text: &str) -> usize {
        self.lines
            .partition_point(|line| line.as_ptr() <= text.as_ptr())
            .saturating_sub(1)
    }

    /// Where the text of a line starts.
    fn start(&self, text: &str) -> usize {
        let line = self.line(text);
        let before = text.as_ptr() as usize - address(self.lines.get(line));
        let before = self.lines[line].get(..before).unwrap_or("");
        self.starts[line] + before.chars().count()
    }

    /// Where the line with this text ends.
    fn line_end(&self, text: &str) -> usize {
        let next = self.starts.get(self.line(text) + 1);
        next.copied().unwrap_or(self.chars.len()) - 1
    }
}

/// How a text goes on after the line where an object ended.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Paragraph,
    Heading,
    Row,
}

/// What the elements are in, which tells whether they can be notes.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// The document or a delimited block.
    Block,
    Item,
    /// An item that starts with a paragraph whatever its text looks like.
    ItemText,
}

impl State<'_> {
    /// Find the texts of a file that go on over other elements.
    pub(super) fn find_run_ons(&mut self, lines: &[&str], included: bool) {
        if !lines.iter().any(|line| may_open(line, Kind::Heading)) {
            return;
        }
        let source = Source::new(lines);
        let lists = std::mem::take(&mut self.lists);
        // Which ends are missing is only known for the elements from there on.
        let unclosed = std::mem::take(&mut self.unclosed);
        let lost_indentation = std::mem::take(&mut self.lost_indentation);
        self.starts_part = !included;
        let extensions = self.extensions;
        self.look_through(lines, &source, Place::Block, 0);
        self.starts_part = false;
        self.extensions = extensions;
        self.lost_indentation = lost_indentation;
        self.unclosed = unclosed;
        self.lists = lists;
    }

    /// Go over the elements as `State::element` does.
    fn look_through(&mut self, lines: &[&str], source: &Source<'_>, place: Place, depth: usize) {
        if depth == MAX_NESTING {
            return;
        }
        let mut starts_text = place == Place::ItemText;
        let mut at = 0;
        while at < lines.len() {
            let mut line = lines[at];
            if std::mem::take(&mut starts_text) {
                let opening = self.take_opening(line);
                at += self.text_length(line, &lines[at..], source, Kind::Paragraph, opening);
                continue;
            }
            if let Some((_, title)) = heading(line) {
                if depth > 0 {
                    return;
                }
                self.starts_part = false;
                let opening = Opening::AtStart;
                at += self.text_length(title, &lines[at..], source, Kind::Heading, opening);
                continue;
            }
            if place == Place::Block
                && let Some((_, first)) = self.defined_note(lines, at)
            {
                line = first;
                self.starts_part = false;
            }
            if line.as_ptr() != lines[at].as_ptr() && self.item_start(line).is_some() {
                // A list that starts beside the label of a note.
                let mut note = vec![line];
                let is_other = |line: &&&str| note_start(line).is_none() && heading(line).is_none();
                note.extend(lines[at + 1..].iter().take_while(is_other));
                at += self.list_length(&note, source, depth);
                continue;
            }
            at += self.element_length(line, &lines[at..], source, place, depth);
        }
    }

    fn element_length(
        &mut self,
        line: &str,
        rest: &[&str],
        source: &Source<'_>,
        place: Place,
        depth: usize,
    ) -> usize {
        let starts_part = self.starts_part;
        let opening = self.take_opening(line);
        if line.trim().is_empty() {
            return 1;
        }
        if let Some((name, arguments)) = block_start(line) {
            let closing = format!("#+end_{name}");
            let is_misread = name == "example" && !arguments.is_empty();
            let Some(end) = self.closing_line(rest, &closing).filter(|_| !is_misread) else {
                return 1;
            };
            if !is_unread(&name) {
                let contents = self.block_contents(&rest[1..end]);
                self.starts_part = true;
                self.look_through(&contents, source, Place::Block, depth + 1);
                self.starts_part = false;
            }
            return end + 1;
        }
        if line.trim_start().starts_with("|-") {
            // Nothing in a rule is read.
            return 1;
        }
        if line.trim_start().starts_with('|') {
            return self.text_length(line, rest, source, Kind::Row, Opening::AtStart);
        }
        if self.item_start(line).is_some() {
            return self.list_length(rest, source, depth);
        }
        if let Some(name) = drawer_start(line)
            && let Some(end) = self.drawer_end(rest)
        {
            if !is_hidden_drawer(name) {
                self.starts_part = true;
                self.look_through(&rest[1..end], source, place, depth + 1);
                self.starts_part = true;
            }
            return end + 1;
        }
        if let Some(value) = inline_metadata(line) {
            return self.text_length(value, rest, source, Kind::Heading, Opening::AtStart);
        }
        if let Some((name, value)) = keyword(line)
            && name == "options"
        {
            self.reader_options(value);
        }
        if self.interrupts(line) {
            return 1;
        }
        if let Some(end) = self.environment(rest) {
            // Nothing in it is an element, nor a note.
            self.run_ons.insert(line, rest[end]);
            self.starts_part = starts_part;
            return end + 1;
        }
        self.text_length(line, rest, source, Kind::Paragraph, opening)
    }

    fn list_length(&mut self, lines: &[&str], source: &Source<'_>, depth: usize) -> usize {
        let Some(first) = self.item_start(lines[0]) else {
            return 1;
        };
        let definitions = first.starts_definitions(lines[0]);
        let mut at = 0;
        while let Some(line) = lines.get(at)
            && let Some(item) = self.item_start(line)
            && item.continues(&first, line, definitions)
        {
            let (length, blocks) = self.item_length(&lines[at..], item.indent);
            let text = item.text(line, definitions);
            let mut body = vec![text];
            let holds_list = definitions && self.item_start(text).is_some();
            body.extend(item_lines(
                &lines[at..at + length],
                &item,
                &blocks,
                holds_list,
            ));
            self.keep_lost_indentation(&lines[at..at + length], &body, &item, &blocks);
            self.starts_part = true;
            self.lists += 1;
            let starts_text = !definitions && self.is_item_text(text);
            let place = if starts_text {
                Place::ItemText
            } else {
                Place::Item
            };
            self.look_through(&body, source, place, depth + 1);
            self.lists -= 1;
            at += length;
        }
        self.starts_part = true;
        at.max(1)
    }

    /// How many of the lines the text at the top takes, which starts with
    /// `first`.
    fn text_length(
        &mut self,
        first: &str,
        lines: &[&str],
        source: &Source<'_>,
        kind: Kind,
        opening: Opening,
    ) -> usize {
        let top = source.line(first);
        let count_from = |last: usize| match kind {
            // A note that is defined at the margin ends any text.
            Kind::Paragraph => self.paragraph_length(lines, last + 1, |index| {
                note_start(source.lines[top + index]).is_some()
            }),
            Kind::Heading | Kind::Row => last + 1,
        };
        let count = count_from(0);
        if source.steps.get() == 0
            || count == lines.len()
            || !may_open(first, kind) && !lines[1..count].iter().any(|line| may_open(line, kind))
        {
            return count;
        }
        let start = source.start(first);
        // The last line that a text up to this place takes.
        let line_at = |place: usize| source.starts.partition_point(|at| *at <= place) - 1 - top;
        let end_of = |place: usize| source.line_end(lines[count_from(line_at(place)) - 1]);
        let no_notes = HashMap::new();
        let no_words = HashMap::new();
        let notes = Notes {
            definitions: &no_notes,
            later: None,
            links: &no_words,
            macros: &no_words,
            steps: &source.steps,
        };
        let beyond = Beyond {
            chars: &source.chars[..source.line_end(lines[lines.len() - 1])],
            ends: &source.ends,
            citation_ends: &source.citation_ends,
            end_of: &end_of,
            is_line: kind != Kind::Paragraph,
            goes_on: &|place| {
                lines.get(line_at(place) + 1).is_some_and(|line| {
                    !self.interrupts(line)
                        && !starts_raw_environment(line)
                        && note_start(line).is_none()
                })
            },
        };
        let own_end = source.line_end(lines[count - 1]);
        let end = inlines::end_of_text(
            &beyond,
            start..own_end,
            kind == Kind::Row,
            opening,
            self.extensions,
            &notes,
        );
        if end == own_end {
            return count;
        }
        let count = line_at(end) + 1;
        let last = lines[count - 1];
        self.run_ons.insert(first, last);
        count
    }
}

/// Whether the line has a character that starts an object without an end.
fn may_open(line: &str, kind: Kind) -> bool {
    // A text of one line can go on with any markup.
    let has_markup = || line.contains(['*', '/', '_', '+', '[', '"', '\'']);
    line.contains(['$', '\\', '=', '~'])
        || line.contains("@@")
        || line.contains("][")
        || line.contains("[cite")
        || kind != Kind::Paragraph && has_markup()
}

#[cfg(test)]
mod tests {
    use crate::linear_time::assert_linear;
    use crate::org::reader::OrgReader;
    use crate::registry::FormatError;
    use crate::registry::{FormatOptions, Reader};
    use folio_core::model::Document;
    use folio_core::resource::{ConversionContext, ResourceOptions, ResourceQuotas};
    use std::time::Duration;

    /// Read a document. Markup that is too ambiguous is refused.
    fn read(source: &str) -> Result<Document, FormatError> {
        let mut context = ConversionContext::new(ResourceOptions {
            input_base: std::env::temp_dir(),
            allowed_roots: Vec::new(),
            search_paths: Vec::new(),
            quotas: ResourceQuotas::default(),
            source: None,
        })
        .unwrap();
        let options = FormatOptions::default();
        OrgReader.read(source.as_bytes(), &options, &mut context)
    }

    #[test]
    fn code_that_would_close_below_repeated_markup_is_not_refused() {
        for unit in ["*_=a_* ", "*_=a ~b_* ", "_=a "] {
            let source = unit.repeat(500) + "\n- 7=\n";
            assert!(read(&source).is_ok(), "{unit}");
        }
    }

    #[test]
    fn long_text_above_code_that_goes_on_is_not_refused() {
        for (unit, below) in [("*=a {{{b ", "- 7=*x"), ("/*_=a b/ ", "- 7=_*")] {
            let source = format!("x {}\n{below}\n", unit.repeat(1_000));
            assert!(read(&source).is_ok(), "{unit}");
        }
    }

    #[test]
    fn markup_too_deep_in_a_line_that_is_given_up_does_not_stop_the_program() {
        for depth in [47, 48, 49, 60, 100] {
            let marks = "*a ".repeat(depth);
            // It may be refused.
            read(&format!("_=a {marks}\n- 7=_x {marks}* _\n")).ok();
        }
    }

    #[test]
    fn markup_in_nested_parts_is_not_read_again_at_every_level() {
        for (start, end) in [("*a_{", "}*"), ("*a [cite:see ", " @k]*")] {
            let source = format!("{}b{}\n", start.repeat(20), end.repeat(20));
            assert!(read(&source).is_ok(), "{start}");
        }
    }

    #[test]
    fn markup_that_closes_where_it_is_too_deep_is_not_refused() {
        let text = "x y ".repeat(1000);
        let (start, end) = ("*a ".repeat(47), "a* ".repeat(47));
        let source = format!("{start}/a *a {text}a* a/ {end}\n");
        assert!(read(&source).is_ok());
    }

    #[test]
    fn a_text_over_many_elements_takes_linear_time() {
        let line = format!("- {}\n", "b".repeat(60));
        assert_linear("\\(a - b \\)", 50_000, Duration::from_secs(2), |size| {
            let source = format!("\\(a\n{}\\)\n", line.repeat(size));
            read(&source).unwrap();
        });
    }

    #[test]
    fn looking_for_ends_below_takes_linear_time() {
        for unit in [
            "\\(a\n\n",
            "\\(a\n* H\ny\\) \\foo ",
            "\\(a \\[b @@c $$d\n\n",
            "\\foo{x\n\n",
            "\\foo{x\n- b\n} ",
            "\\begin{align}\n- a\n",
            "\\begin{foo}\n[fn:1] a\n",
            "\\begin{foo}\n* a\n\\end{foo}\n",
            ":END:\n[fn:1] a\n",
            "*a /b \\(x\n\ny\\) ",
            "- a \\(x\n",
            "[fn:1] a \\(x\n",
            "[fn:: \\(x\n\ny\\) ",
            "* a \\(x\n",
            "| \\(x\n",
            "=a\n- b\n",
            "=a\n- b= ",
            "#+title: *a /b _c\nd\n",
            "* [fn:: a\nb\n",
            "* [[a][b\nc\n",
            "* a\\\\\n",
            "a [cite:@k\n\n",
            "a [cite:x\n\n] ",
            "* a [cite:@k [x\n- b] ",
            "a [cite:@k [cite:@k\n\nb]] ",
            "[fn:1] a\n- b\n#+title: c[fn:1]\n",
            "#+begin_quote\n[fn:1] a\n",
            "a*b",
            "a*b/c+d",
            "#+options: ':t\n\"a *b 'c ",
            "* \"a\nb\n",
            "\\foo\n[fn:1] a\n",
            "\\foo[a\n[fn:1] ",
            "\\foo\\foo \\foo\n[1]\n",
            "a=b~c",
            "- a=b\n  # c\n",
            "a_{b}*c",
            "[[a][b]]/c",
            "*a\n/b/\n",
            "*a\n/b _c_\n",
            "/*_=a b/\n- 7=_*\n",
            "[[a][b]] ",
            "[fn:: a ",
            "[fn:x: a ",
            "[fn:: *a_{b /c/} ",
            "[fn:: \\(x y\\) ",
            "[fn:: a\n",
            "[[u][]] a\n",
        ] {
            assert_linear(unit, 8_000, Duration::from_secs(10), |size| {
                // What is refused has to be refused in time too.
                read(&unit.repeat(size)).ok();
            });
        }
    }
}
