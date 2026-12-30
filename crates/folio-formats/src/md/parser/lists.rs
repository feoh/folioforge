//! Bullet, ordered, example, task and definition lists.
use super::scan;
use super::{Origin, Parser, sequence};
use folio_core::model::{Block, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle};
use std::collections::hash_map::Entry;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum MarkerKind {
    Bullet,
    Definition,
    Ordered {
        number: i64,
        style: ListNumberStyle,
        delimiter: ListNumberDelimiter,
        /// Label of an example item, possibly empty.
        example: Option<String>,
    },
}

#[derive(Clone, Debug)]
pub(super) struct Marker {
    pub kind: MarkerKind,
    /// Where the item's content starts.
    content: usize,
    /// Width of the line up to the content.
    width: usize,
}

fn roman_value(text: &str) -> Option<i64> {
    let mut rest = text.to_ascii_uppercase();
    let mut total = 0;
    for (symbol, value, repeat) in [
        ("M", 1000, 9),
        ("CM", 900, 1),
        ("D", 500, 1),
        ("CD", 400, 1),
        ("C", 100, 3),
        ("XC", 90, 1),
        ("L", 50, 1),
        ("XL", 40, 1),
        ("X", 10, 3),
        ("IX", 9, 1),
        ("V", 5, 1),
        ("IV", 4, 1),
        ("I", 1, 3),
    ] {
        for _ in 0..repeat {
            let Some(next) = rest.strip_prefix(symbol) else {
                break;
            };
            rest = next.to_owned();
            total += value;
        }
    }
    (rest.is_empty() && total > 0).then_some(total)
}

/// Interpret an alphabetic or numeric label, given the style of the list it
/// would continue. Without one, `i` is roman and other single letters alphabetic.
fn label_number(label: &str, expected: Option<ListNumberStyle>) -> Option<(i64, ListNumberStyle)> {
    use ListNumberStyle::{Decimal, DefaultStyle, LowerAlpha, LowerRoman, UpperAlpha, UpperRoman};
    if label == "#" {
        return Some((1, expected.unwrap_or(DefaultStyle)));
    }
    if label.bytes().all(|byte| byte.is_ascii_digit()) {
        return Some((label.parse().ok()?, Decimal));
    }
    let lower = label.bytes().all(|byte| byte.is_ascii_lowercase());
    if !lower && !label.bytes().all(|byte| byte.is_ascii_uppercase()) {
        return None;
    }
    let (alpha, roman) = if lower {
        (LowerAlpha, LowerRoman)
    } else {
        (UpperAlpha, UpperRoman)
    };
    let as_alpha = || {
        (label.len() == 1)
            .then(|| i64::from(label.as_bytes()[0].to_ascii_lowercase() - b'a') + 1)
            .map(|number| (number, alpha))
    };
    let as_roman = || roman_value(label).map(|number| (number, roman));
    match expected {
        Some(style) if style == alpha => as_alpha(),
        Some(style) if style == roman => as_roman(),
        Some(_) => None,
        None if matches!(label, "i" | "I") => as_roman(),
        None => as_alpha().or_else(as_roman),
    }
}

impl Parser<'_> {
    pub(super) fn list_start(&self, at: usize) -> Option<Marker> {
        self.bullet_marker(at)
            .or_else(|| self.ordered_marker(at, None))
            .or_else(|| {
                self.definition_marker(at).map(|(content, width)| Marker {
                    kind: MarkerKind::Definition,
                    content,
                    width,
                })
            })
    }

    /// Position after the blanks that separate the marker of the line at `line`
    /// from its content, and the width of the line up to there. `at` is the end
    /// of the marker.
    fn marker_gap(&self, line: usize, at: usize) -> Option<(usize, usize)> {
        let marker = at - line;
        let text = &self.source.text[at..];
        let gap = text.len() - text.trim_start_matches([' ', '\t']).len();
        if text[gap..].starts_with('\n') || text[gap..].is_empty() {
            return Some((at + gap, marker + gap));
        }
        let tab = self.options.tab_stop;
        let width = text[..gap].bytes().fold(marker, |column, blank| {
            if blank == b'\t' {
                (column / tab + 1).saturating_mul(tab)
            } else {
                column + 1
            }
        });
        match width - marker {
            0 => None,
            1..=4 => Some((at + gap, width)),
            // One blank belongs to the marker; the rest of a tab is no code.
            _ if text.starts_with('\t') => Some((at + gap, marker + 1)),
            _ => Some((at + 1, marker + 1)),
        }
    }

    /// The position after the first `columns` of the line at `at` if they are
    /// blank, and how many columns of a tab that they end in remain.
    fn dedented(&self, mut at: usize, columns: usize) -> Option<(usize, usize)> {
        let mut left = columns;
        while left > 0 {
            match self.source.text.as_bytes().get(at)? {
                b' ' => left -= 1,
                b'\t' if self.options.tab_stop >= left => {
                    return Some((at + 1, self.options.tab_stop - left));
                }
                b'\t' => left -= self.options.tab_stop,
                _ => return None,
            }
            at += 1;
        }
        Some((at, 0))
    }

    fn after_blanks(&self, at: usize) -> usize {
        let text = &self.source.text[at..];
        at + text.len() - text.trim_start_matches([' ', '\t']).len()
    }

    fn bullet_marker(&self, at: usize) -> Option<Marker> {
        let text = &self.source.text;
        let indent = scan::spaces(&text[at..]);
        let mark = at + indent;
        if indent >= self.options.tab_stop
            || !text[mark..].starts_with(['*', '+', '-'])
            || self.is_rule(at)
        {
            return None;
        }
        let (content, width) = self.marker_gap(at, mark + 1)?;
        Some(Marker {
            kind: MarkerKind::Bullet,
            content,
            width,
        })
    }

    pub(super) fn ordered_marker(
        &self,
        at: usize,
        expected: Option<(ListNumberStyle, ListNumberDelimiter)>,
    ) -> Option<Marker> {
        use ListNumberDelimiter::{DefaultDelim, OneParen, Period, TwoParens};
        let text = &self.source.text;
        let indent = scan::spaces(&text[at..]);
        if indent >= self.options.tab_stop {
            return None;
        }
        let mut pos = at + indent;
        let rest = &text[pos..];
        if rest.starts_with("p. ") && rest[3..].starts_with(|ch: char| ch.is_ascii_digit()) {
            return None;
        }
        let open = rest.starts_with('(');
        pos += usize::from(open);
        let rest = &text[pos..];
        let (label, example) = if let Some(body) = rest.strip_prefix('@') {
            let length = body
                .find(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '-' | '_')))
                .unwrap_or(body.len());
            (&rest[..=length], Some(body[..length].to_owned()))
        } else if rest.starts_with('#') {
            (&rest[..1], None)
        } else {
            let length = rest
                .find(|ch: char| !ch.is_ascii_alphanumeric())
                .unwrap_or(rest.len());
            (&rest[..length], None)
        };
        if label.is_empty() {
            return None;
        }
        pos += label.len();
        let mut delimiter = match (open, text[pos..].chars().next()?) {
            (true, ')') => TwoParens,
            (false, ')') => OneParen,
            (false, '.') => Period,
            _ => return None,
        };
        pos += 1;
        if !self.ext.fancy_lists
            && !open
            && delimiter == OneParen
            && label.starts_with(|ch: char| ch.is_ascii_digit())
        {
            return None;
        }
        let (number, style) = if let Some(label) = &example {
            // A label that is used again keeps its number.
            let known = self.defined.examples.get(label).copied();
            (known.unwrap_or(self.next_example), ListNumberStyle::Example)
        } else {
            label_number(label, expected.map(|(style, _)| style))?
        };
        if label == "#" && delimiter == Period {
            delimiter = expected
                .map(|(_, delimiter)| delimiter)
                .filter(|delimiter| matches!(delimiter, Period))
                .unwrap_or(DefaultDelim);
        }
        if let Some((expected_style, expected_delimiter)) = expected {
            let same_delimiter = delimiter == expected_delimiter
                || (expected_delimiter == DefaultDelim && delimiter == Period);
            let same_style = style == expected_style
                || (label == "#" || expected_style == ListNumberStyle::DefaultStyle);
            if !same_delimiter || !same_style {
                return None;
            }
        }
        // `B. Smith` is more likely a name than a list item.
        let initial = delimiter == Period
            && (style == ListNumberStyle::UpperAlpha
                || (style == ListNumberStyle::UpperRoman
                    && matches!(number, 1 | 5 | 10 | 50 | 100 | 500 | 1000)));
        if initial && scan::spaces(&text[pos..]) == 1 && !self.blank_at(pos) {
            return None;
        }
        let (content, mut width) = self.marker_gap(at, pos)?;
        if example.is_some() && text[pos..content].contains('\t') {
            width = pos + 1 - at;
        }
        Some(Marker {
            kind: MarkerKind::Ordered {
                number,
                style,
                delimiter,
                example,
            },
            content,
            width,
        })
    }

    pub(super) fn bullet_list(&mut self, out: &mut Vec<Block>) -> bool {
        let mut items = Vec::new();
        while self.is_ended(self.source.pos)
            && let Some(marker) = self.bullet_marker(self.source.pos)
        {
            items.push(self.list_item(&marker));
            if self.error.is_some() {
                break;
            }
        }
        if items.is_empty() {
            return false;
        }
        compact(&mut items);
        out.push(Block::BulletList(items));
        true
    }

    pub(super) fn ordered_list(&mut self, out: &mut Vec<Block>) -> bool {
        let Some(first) = self
            .ordered_marker(self.source.pos, None)
            .filter(|_| self.is_ended(self.source.pos))
        else {
            return false;
        };
        let MarkerKind::Ordered {
            number,
            style,
            delimiter,
            ..
        } = first.kind
        else {
            return false;
        };
        let plain = matches!(
            style,
            ListNumberStyle::DefaultStyle | ListNumberStyle::Decimal
        ) && matches!(
            delimiter,
            ListNumberDelimiter::DefaultDelim | ListNumberDelimiter::Period
        );
        let accepted = match style {
            ListNumberStyle::Example => {
                self.ext.example_lists
                    && (self.ext.fancy_lists || delimiter == ListNumberDelimiter::Period)
            }
            _ => plain || self.ext.fancy_lists,
        };
        if !accepted {
            return false;
        }
        // Inside an item, `1984. ...` is more likely prose than a list.
        if self.in_list_item && number != 1 {
            return false;
        }
        let mut items = Vec::new();
        while self.is_ended(self.source.pos)
            && let Some(marker) = self.ordered_marker(self.source.pos, Some((style, delimiter)))
        {
            if let MarkerKind::Ordered {
                example: Some(label),
                ..
            } = &marker.kind
            {
                let number = self.next_example;
                if label.is_empty() {
                    self.next_example += 1;
                } else if let Entry::Vacant(vacant) = self.defined.examples.entry(label.clone()) {
                    vacant.insert(number);
                    self.next_example += 1;
                }
            }
            items.push(self.list_item(&marker));
            if self.error.is_some() {
                break;
            }
        }
        compact(&mut items);
        let start = if self.ext.startnum || style == ListNumberStyle::Example {
            number
        } else {
            1
        };
        let (style, delimiter) = if self.ext.fancy_lists || style == ListNumberStyle::Example {
            (style, delimiter)
        } else {
            (
                ListNumberStyle::DefaultStyle,
                ListNumberDelimiter::DefaultDelim,
            )
        };
        out.push(Block::OrderedList(
            ListAttributes {
                start,
                style,
                delimiter,
            },
            items,
        ));
        true
    }

    fn list_item(&mut self, marker: &Marker) -> Vec<Block> {
        let indent = if self.ext.four_space_rule {
            4
        } else {
            marker.width
        };
        let start = self.source.pos;
        let raw = self.item_text(marker.content, indent);
        let origin = self.item_origin(start, self.source.pos, &raw);
        let outer = std::mem::replace(&mut self.in_list_item, true);
        let mut blocks = self.nested_tight_blocks(raw, origin);
        self.in_list_item = outer;
        if self.ext.task_lists {
            mark_task(&mut blocks);
        }
        blocks
    }

    /// Collect an item's text without its indentation and move past it.
    fn item_text(&mut self, content: usize, indent: usize) -> String {
        let text = self.text();
        let mut raw = String::new();
        let mut at = self.copy_line(content, &mut raw);
        // Lines of the first paragraph may be indented less than the content.
        while self.is_ended(at)
            && !self.blank_at(at)
            && self.list_start(at).is_none()
            && !self.opens_code_fence(at)
            && !self.closes_container(at)
        {
            let dedented = self.dedented(at, indent);
            if dedented
                .is_some_and(|(start, _)| self.list_start(self.after_blanks(start)).is_some())
            {
                break;
            }
            at = self.copy_dedented(dedented.unwrap_or((at, 0)), &mut raw);
        }
        loop {
            let next = self.skip_blank_lines(at);
            for _ in 0..text[at..next].matches('\n').count() {
                raw.push('\n');
            }
            let continued = self.dedented(next, indent).filter(|_| {
                next < text.len()
                    && !self.closes_container(next)
                    && (next > at
                        || self.is_ended(at)
                        || self.list_start(self.after_blanks(at)).is_some())
            });
            at = next;
            let Some(start) = continued else {
                break;
            };
            at = self.copy_dedented(start, &mut raw);
            while at < text.len() && !self.blank_at(at) && !self.closes_container(at) {
                let dedented = self.dedented(at, indent);
                if dedented.is_none() && self.list_start(at).is_some() {
                    break;
                }
                at = self.copy_dedented(dedented.unwrap_or((at, 0)), &mut raw);
            }
        }
        self.source.pos = at;
        end_line(&mut raw);
        raw
    }

    fn opens_code_fence(&self, at: usize) -> bool {
        self.source.text[at..]
            .trim_start_matches(' ')
            .starts_with(['`', '~'])
            && self.code_fence(at).is_some()
    }

    fn copy_dedented(&self, (start, blanks): (usize, usize), raw: &mut String) -> usize {
        raw.extend(std::iter::repeat_n(' ', blanks));
        self.copy_line(start, raw)
    }

    fn copy_line(&self, start: usize, raw: &mut String) -> usize {
        let end = self.next_line(start);
        raw.push_str(&self.source.text[start..end]);
        end
    }

    // Definition lists

    /// Where the text after a `:` or `~` definition marker at `at` starts, and
    /// the width of the line up to there.
    fn definition_marker(&self, at: usize) -> Option<(usize, usize)> {
        let text = &self.source.text[at..];
        let indent = scan::spaces(text);
        if indent >= self.options.tab_stop || !text[indent..].starts_with([':', '~']) {
            return None;
        }
        let after_marker = at + indent + 1;
        let content = self.after_blanks(after_marker);
        if self.source.text[after_marker..content].contains('\t') {
            return self.marker_gap(at, after_marker);
        }
        (content > after_marker || self.blank_at(after_marker)).then_some((content, content - at))
    }

    /// Where the first definition of a term on the line at `at` starts.
    fn term_definition(&self, at: usize) -> Option<usize> {
        if self.at_end() || self.blank_at(at) {
            return None;
        }
        let mut next = self.next_line(at);
        if self.blank_at(next) {
            next = self.next_line(next);
        }
        (self.is_ended(next) && self.definition_marker(next).is_some()).then_some(next)
    }

    pub(super) fn definition_list(&mut self, out: &mut Vec<Block>) -> bool {
        let mut at = self.source.pos;
        let Some(first) = self.term_definition(at) else {
            return false;
        };
        // `text`, blank, `: caption`, table is a table, not a definition.
        if first > self.next_line(at) && self.is_table_at(first) {
            return false;
        }
        let text = self.text();
        let mut items = Vec::new();
        loop {
            let term = text[at..self.line_end(at)].to_owned();
            let mut raws = Vec::new();
            at = self.next_line(at);
            let tight = !self.blank_at(at);
            loop {
                let blank = self.blank_at(at);
                let start = if blank { self.next_line(at) } else { at };
                if !self.is_ended(start) {
                    break;
                }
                let Some((content, width)) = self.definition_marker(start) else {
                    break;
                };
                let indent = if self.ext.four_space_rule { 4 } else { width };
                let (mut raw, end) = self.definition_text(content, indent);
                end_line(&mut raw);
                let origin = self.item_origin(start, end, &raw);
                raws.push((raw, origin));
                at = end;
            }
            let term = sequence::trim(self.nested_inlines(term));
            let mut definitions = Vec::new();
            for (raw, origin) in raws {
                let outer = std::mem::replace(&mut self.in_list_item, true);
                let mut blocks = self.nested_tight_blocks(raw, origin);
                self.in_list_item = outer;
                if tight {
                    for block in &mut blocks {
                        if let Block::Para(inlines) = block {
                            *block = Block::Plain(std::mem::take(inlines));
                        }
                    }
                }
                definitions.push(blocks);
            }
            items.push((term, definitions));
            let next = self.skip_blank_lines(at);
            if self.error.is_some() || self.term_definition(next).is_none() {
                at = next;
                break;
            }
            at = next;
        }
        self.source.pos = at;
        out.push(Block::DefinitionList(items));
        true
    }

    /// Text parsed without a guaranteed blank line at its end.
    fn nested_tight_blocks(&mut self, text: String, origin: Origin) -> Vec<Block> {
        self.nested(text, origin, |parser| parser.blocks())
    }

    /// The origin of the text `raw` of an item from `start` to `end`.
    fn item_origin(&self, start: usize, end: usize, raw: &str) -> Origin {
        let lines = raw.matches('\n').count();
        let origin = self.source.origin_from(start, lines);
        match (origin, self.source.origin) {
            (Origin::Input { line, column, .. }, Origin::Input { last_line, .. })
                if end == self.source.text.len() =>
            {
                Origin::Input {
                    line,
                    column,
                    last_line,
                }
            }
            _ => origin,
        }
    }

    fn definition_text(&self, start: usize, indent: usize) -> (String, usize) {
        let text = &self.source.text;
        let mut raw = String::new();
        let mut at = self.copy_line(start, &mut raw);
        loop {
            while at < text.len() && !self.blank_at(at) && !self.closes_container(at) {
                let dedented = self.dedented(at, indent);
                if dedented.is_none()
                    && (self.definition_marker(at).is_some()
                        || self.list_start(at).is_some()
                        || self.code_fence(at).is_some())
                {
                    break;
                }
                at = self.copy_dedented(dedented.unwrap_or((at, 0)), &mut raw);
            }
            let next = self.skip_blank_lines(at);
            if next > at {
                raw.push_str(&"\n".repeat(text[at..next].matches('\n').count()));
            }
            let Some(start) = self.dedented(next, indent).filter(|_| next < text.len()) else {
                return (raw, at);
            };
            at = self.copy_dedented(start, &mut raw);
        }
    }
}

/// The text of an item that ends the text around it can lack its line feed.
fn end_line(raw: &mut String) {
    if !raw.ends_with('\n') {
        raw.push('\n');
    }
}

/// A list is tight when only its very last block would be a paragraph; if any
/// other paragraph exists, plain text becomes paragraphs too.
pub(super) fn compact(items: &mut [Vec<Block>]) {
    let paragraphs = items
        .iter()
        .flatten()
        .filter(|block| matches!(block, Block::Para(_)))
        .count();
    if paragraphs == 0 {
        return;
    }
    let last = items.last_mut().and_then(|item| item.last_mut());
    if paragraphs == 1
        && let Some(last @ Block::Para(_)) = last
    {
        if let Block::Para(inlines) = last {
            *last = Block::Plain(std::mem::take(inlines));
        }
        return;
    }
    for block in items.iter_mut().flatten() {
        if let Block::Plain(inlines) = block {
            *block = Block::Para(std::mem::take(inlines));
        }
    }
}

/// Turn a leading `[ ]` or `[x]` into a ballot box.
fn mark_task(blocks: &mut [Block]) {
    let Some(Block::Plain(inlines) | Block::Para(inlines)) = blocks.first_mut() else {
        return;
    };
    let (length, mark) = match inlines.as_slice() {
        [
            Inline::Str(open),
            Inline::Space,
            Inline::Str(close),
            Inline::Space,
            ..,
        ] if open == "[" && close == "]" => (3, "\u{2610}"),
        [Inline::Str(mark), Inline::Space, ..] if mark == "[x]" || mark == "[X]" => (1, "\u{2612}"),
        _ => return,
    };
    inlines.splice(..length, [Inline::Str(mark.into())]);
}
