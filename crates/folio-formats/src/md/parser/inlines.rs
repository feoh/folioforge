//! Inline constructs, tried in Pandoc's order at each position.
use super::attributes::{attributes, raw_attribute};
use super::blocks::{html_attr, note_label};
use super::scan::{self, TagKind};
use super::{
    Checkpoint, CodeMarks, Construct, DollarMarks, MAX_REPEATED_SEARCHES, NOTE_MARKER, Origin,
    Parser, QuoteContext, macros, sequence, tex,
};
use crate::common::emoji::EMOJI;
use folio_core::model::{Attr, Block, Citation, CitationMode, Inline, MathType, QuoteType, Target};
use std::collections::HashMap;

/// Words that keep the following space from breaking the line.
const ABBREVIATIONS: &[&str] = &[
    "Apr.", "Aug.", "Bros.", "Capt.", "Co.", "Corp.", "Dec.", "Dr.", "Feb.", "Fr.", "Gen.", "Gov.",
    "Hon.", "Inc.", "Jan.", "Jr.", "Jul.", "Jun.", "Ltd.", "M.A.", "M.D.", "Mar.", "Mr.", "Mrs.",
    "Ms.", "No.", "Nov.", "Oct.", "Ph.D.", "Pres.", "Prof.", "Rep.", "Rev.", "Sen.", "Sep.",
    "Sept.", "Sgt.", "Sr.", "St.", "aet.", "aetat.", "al.", "bk.", "c.", "cf.", "ch.", "chap.",
    "chs.", "col.", "cp.", "d.", "e.g.", "ed.", "eds.", "esp.", "f.", "fasc.", "ff.", "fig.",
    "fl.", "fol.", "fols.", "i.e.", "ill.", "incl.", "n.", "n.b.", "nn.", "p.", "pp.", "pt.",
    "q.v.", "s.v.", "s.vv.", "saec.", "sec.", "univ.", "viz.", "vol.", "vs.",
];

fn is_word(ch: char) -> bool {
    crate::tiki::identifiers::is_alpha_num(ch)
}

fn invalid_base64_data_uri(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("data") {
        return false;
    }
    let Some((metadata, payload)) = rest.split_once(',') else {
        return false;
    };
    if !metadata.ends_with(";base64") {
        return false;
    }
    let mut padding = false;
    let mut bytes = payload.bytes();
    while let Some(byte) = bytes.next() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'%' {
            let Some(high) = bytes.next() else {
                return true;
            };
            let Some(low) = bytes.next() else {
                return true;
            };
            if !high.is_ascii_hexdigit() || !low.is_ascii_hexdigit() {
                return true;
            }
            continue;
        }
        match byte {
            b'=' => padding = true,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' if !padding => {}
            _ => return true,
        }
    }
    false
}

impl Parser<'_> {
    /// Parse inlines to the end of the text.
    pub(super) fn all_inlines(&mut self) -> Vec<Inline> {
        let mut inlines = Vec::new();
        while self.inline(&mut inlines) {}
        inlines
    }

    /// Parse one inline; `false` when nothing at this position is inline.
    pub(super) fn inline(&mut self, out: &mut Vec<Inline>) -> bool {
        let Some(ch) = self.peek() else {
            return false;
        };
        if self.error.is_some() {
            return false;
        }
        match ch {
            '\n' => return self.line_feed(out),
            ' ' | '\t' => {
                self.blank(out);
                return true;
            }
            '`' if self.code_span(out) => return true,
            '*' | '_' if self.emphasis(ch, out) => return true,
            '^' if self.superscript(out) => return true,
            '~' if self.strikeout_or_subscript(out) => return true,
            '=' if self.ext.mark && self.mark(out) => return true,
            '$' if self.ext.tex_math_dollars && self.dollar_math(out) => return true,
            '[' if self.bracket(out) => return true,
            '!' if self.image(out) => return true,
            '<' => {
                if self.angle(out) {
                    return true;
                }
                if self.starts_html_block() {
                    return false;
                }
            }
            '\\' => return self.backslash(out),
            '@' if self.at_sign(out) => return true,
            '&' => {
                if let Some((text, length)) = scan::character_reference(self.rest()) {
                    self.source.pos += length;
                    sequence::text(out, &text);
                    return true;
                }
            }
            ':' if self.ext.emoji && self.emoji(out) => return true,
            '"' | '\'' | '-' | '.'
                if (ch == '-' && self.ext.citations && self.suppressed_author(out))
                    || (self.ext.smart && self.smart(ch, out)) =>
            {
                return true;
            }
            _ => {}
        }
        if self.ext.autolink_bare_uris && is_word(ch) && self.bare_uri(out) {
            return true;
        }
        if is_word(ch) || (ch == '.' && !self.rest().starts_with("..")) {
            self.word(out);
        } else {
            self.source.pos += ch.len_utf8();
            let mut buffer = [0; 4];
            sequence::text(out, ch.encode_utf8(&mut buffer));
        }
        true
    }

    fn starts_html_block(&self) -> bool {
        self.ext.raw_html
            && self.source.html_tag(self.source.pos).is_some_and(|tag| {
                tag.kind != TagKind::Comment
                    && (tag.is_block() && !tag.is_inline()
                        || self.closes_html_block(self.source.pos))
            })
    }

    // Text

    fn line_feed(&mut self, out: &mut Vec<Inline>) -> bool {
        if !self.line_continues(self.source.pos) {
            return false;
        }
        self.source.pos += 1;
        if self.at_end() {
            return true;
        }
        if self.ext.ignore_line_breaks && !self.ext.hard_line_breaks {
            return true;
        }
        self.source.pos += scan::spaces(self.rest());
        if self.ext.hard_line_breaks {
            sequence::push(out, Inline::LineBreak);
        } else {
            sequence::push(out, Inline::SoftBreak);
        }
        true
    }

    fn blank(&mut self, out: &mut Vec<Inline>) {
        let length = self.rest().len() - self.rest().trim_start_matches([' ', '\t']).len();
        self.source.pos += length;
        if length > 1 && self.rest().starts_with('\n') && self.line_continues(self.source.pos) {
            self.source.pos += 1;
            self.source.pos += scan::spaces(self.rest());
            sequence::push(out, Inline::LineBreak);
        } else {
            sequence::push(out, Inline::Space);
        }
    }

    fn word(&mut self, out: &mut Vec<Inline>) {
        let rest = self.rest();
        let mut length = 0;
        while let Some(ch) = rest[length..].chars().next() {
            if !(is_word(ch) || (ch == '.' && !rest[length + 1..].starts_with('.'))) {
                break;
            }
            length += ch.len_utf8();
        }
        let start = self.source.pos;
        self.source.pos += length;
        self.source.last_word = self.source.pos;
        let text = self.text();
        let word = &text[start..start + length];
        sequence::text(out, word);
        if self.ext.smart
            && self.rest().starts_with([' ', '\t'])
            && self.is_abbreviation(word)
            && (!text[..start].ends_with('@') || text[..start].ends_with("\\@"))
        {
            let spaces = scan::spaces(self.rest());
            let next = &self.rest()[spaces..];
            if next.chars().next().is_none_or(|ch| match ch {
                // Two spaces break the line, unless the text ends there.
                '\n' => spaces == 1 || !self.line_continues(self.source.pos + spaces),
                '@' => !self.names_source(next),
                '-' if next.starts_with("-@") => !self.names_source(&next[1..]),
                '[' => !self.cites(spaces),
                _ => true,
            }) {
                self.source.pos += spaces;
                sequence::text(out, "\u{a0}");
            }
        }
    }

    fn is_abbreviation(&self, word: &str) -> bool {
        match &self.options.reading.abbreviations {
            Some(given) => given.contains(word),
            None => ABBREVIATIONS.binary_search(&word).is_ok(),
        }
    }

    /// Whether text that starts with `@` has the key of a source, not the label
    /// of an example before it.
    fn names_source(&self, text: &str) -> bool {
        let key = text[1..].trim_start_matches('{');
        let end = key
            .find(|ch: char| !(is_word(ch) || matches!(ch, '-' | '_')))
            .unwrap_or(key.len());
        let starts = key.starts_with(|ch: char| is_word(ch) || matches!(ch, '_' | '*'));
        // Keys may go on after punctuation, but labels end there.
        let mut rest = key[end..].chars();
        let longer = rest.next().is_some_and(|ch| ":.#$%&+?<>~/".contains(ch))
            && rest.next().is_some_and(is_word);
        starts && (longer || !self.defined.examples.contains_key(&key[..end]))
    }

    /// Whether a citation or note follows the next `skip` bytes.
    fn cites(&self, skip: usize) -> bool {
        let rest = &self.rest()[skip..];
        rest.starts_with("[^") || rest.starts_with("[@") || rest.starts_with("[-@")
    }

    // Smart punctuation

    fn smart(&mut self, ch: char, out: &mut Vec<Inline>) -> bool {
        match ch {
            '\'' => {
                self.source.pos += 1;
                if self.single_quoted(out) {
                    return true;
                }
                sequence::text(out, "\u{2019}");
            }
            '"' => {
                self.source.pos += 1;
                if self.double_quoted(out) {
                    return true;
                }
                sequence::text(out, "\u{201d}");
            }
            '-' => {
                // No dash takes more than three of them.
                let run = self
                    .rest()
                    .bytes()
                    .take(3)
                    .take_while(|byte| *byte == b'-')
                    .count();
                let (length, dash) = match (self.ext.old_dashes, run) {
                    (_, 0 | 1) if !self.ext.old_dashes => return false,
                    (true, 1) => {
                        if !self.rest()[1..].starts_with(|ch: char| ch.is_ascii_digit()) {
                            return false;
                        }
                        (1, "\u{2013}")
                    }
                    (true, _) => (2, "\u{2014}"),
                    (false, 2) => (2, "\u{2013}"),
                    (false, _) => (3, "\u{2014}"),
                };
                self.source.pos += length;
                sequence::text(out, dash);
            }
            '.' => {
                if !self.rest().starts_with("...") {
                    return false;
                }
                self.source.pos += 3;
                sequence::text(out, "\u{2026}");
            }
            _ => return false,
        }
        true
    }

    /// Continue after an opening `"`.
    fn double_quoted(&mut self, out: &mut Vec<Inline>) -> bool {
        if self.quote != QuoteContext::Double && self.rest().starts_with('"') {
            sequence::text(out, "\u{201c}");
            return true;
        }
        if self.quote == QuoteContext::Double
            || self.source.last_word == self.source.pos - 1
            || self.peek().is_none_or(scan::is_space)
        {
            return false;
        }
        if !self.rest().contains('"') {
            sequence::text(out, "\u{201c}");
            return true;
        }
        let saved = self.checkpoint();
        let outer = std::mem::replace(&mut self.quote, QuoteContext::Double);
        let (inlines, closed) = self.deeper(|parser| {
            let mut inlines = Vec::new();
            loop {
                if parser.rest().starts_with('"') {
                    parser.source.pos += 1;
                    return (inlines, true);
                }
                if !parser.inline(&mut inlines) {
                    return (inlines, false);
                }
            }
        });
        self.quote = outer;
        if closed {
            let inlines = sequence::trim(inlines);
            sequence::push(out, Inline::Quoted(QuoteType::DoubleQuote, inlines));
        } else {
            // The marks behind it can start quotations of their own.
            self.restore(saved);
            sequence::text(out, "\u{201c}");
        }
        true
    }

    /// Continue after an opening `'`.
    fn single_quoted(&mut self, out: &mut Vec<Inline>) -> bool {
        let start = self.source.pos;
        let next = self.peek();
        // A quotation can start with an apostrophe only before a letter or digit.
        let second = self.rest().strip_prefix('\'');
        if self.quote == QuoteContext::Single
            || self.source.last_word == start - 1
            || next.is_none_or(scan::is_space)
            || second.is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
            || self
                .source
                .failed
                .contains(&(Construct::SingleQuote, start))
            || !self.source.closes_quotation(start)
        {
            return false;
        }
        let outer = std::mem::replace(&mut self.quote, QuoteContext::Single);
        let saved = self.checkpoint();
        let result = self.deeper(|parser| {
            let mut inlines = Vec::new();
            loop {
                if parser.rest().starts_with('\'')
                    && !inlines.is_empty()
                    && !parser.rest()[1..].starts_with(is_word)
                {
                    parser.source.pos += 1;
                    return Some(inlines);
                }
                if !parser.inline(&mut inlines) {
                    return None;
                }
            }
        });
        self.quote = outer;
        let Some(inlines) = result else {
            self.restore(saved);
            self.source.failed.insert((Construct::SingleQuote, start));
            return false;
        };
        let inlines = sequence::trim(inlines);
        sequence::push(out, Inline::Quoted(QuoteType::SingleQuote, inlines));
        true
    }

    pub(super) fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            pos: self.source.pos,
            last_word: self.source.last_word,
            note_number: self.note_number,
            macros: self.macros.checkpoint(),
            warnings: self.warnings.len(),
        }
    }

    pub(super) fn restore(&mut self, saved: Checkpoint) {
        self.source.pos = saved.pos;
        self.source.last_word = saved.last_word;
        self.note_number = saved.note_number;
        self.macros.restore(saved.macros);
        self.warnings.truncate(saved.warnings);
    }

    // Emphasis

    fn emphasis(&mut self, mark: char, out: &mut Vec<Inline>) -> bool {
        if mark == '_' && self.ext.intraword_underscores && self.source.last_word == self.source.pos
        {
            return false;
        }
        let run = scan::run(self.rest(), mark);
        self.source.pos += run;
        let literal = |count: usize| mark.to_string().repeat(count);
        if run > 3 || matches!(self.peek(), None | Some(' ' | '\t')) {
            sequence::text(out, &literal(run));
            return true;
        }
        let inlines = self.deeper(|parser| match run {
            1 => parser.single_emphasis(mark, Vec::new()),
            2 => parser.double_emphasis(mark, Vec::new()),
            _ => parser.triple_emphasis(mark),
        });
        sequence::extend(out, inlines);
        true
    }

    /// Whether `count` closing marks start at the current position.
    fn closes(&self, mark: char, count: usize) -> bool {
        let rest = self.rest();
        scan::run(rest, mark) >= count
            && (mark == '*'
                || !self.ext.intraword_underscores
                || !rest[count..].starts_with(is_word))
    }

    fn close(&mut self, count: usize) {
        self.source.pos += count;
        self.source.last_word = self.source.pos;
    }

    fn single_emphasis(&mut self, mark: char, mut inner: Vec<Inline>) -> Vec<Inline> {
        loop {
            if self.closes(mark, 1) {
                // Two marks open strong text unless the first one closes this.
                let nested = scan::run(self.rest(), mark) >= 2 && {
                    let before = self.source.pos;
                    self.source.pos += 2;
                    let opens = !self.closes(mark, 1);
                    if !opens {
                        self.source.pos = before;
                    }
                    opens
                };
                if !nested {
                    self.close(1);
                    return vec![Inline::Emph(inner)];
                }
                let strong = self.deeper(|parser| parser.double_emphasis(mark, Vec::new()));
                sequence::extend(&mut inner, strong);
            } else if !self.inline(&mut inner) {
                let mut out = vec![Inline::Str(mark.to_string())];
                sequence::extend(&mut out, inner);
                return out;
            }
        }
    }

    fn double_emphasis(&mut self, mark: char, mut inner: Vec<Inline>) -> Vec<Inline> {
        loop {
            if self.closes(mark, 2) {
                self.close(2);
                return vec![Inline::Strong(inner)];
            }
            if !self.inline(&mut inner) {
                let mut out = vec![Inline::Str(mark.to_string().repeat(2))];
                sequence::extend(&mut out, inner);
                return out;
            }
        }
    }

    fn triple_emphasis(&mut self, mark: char) -> Vec<Inline> {
        let mut inner = Vec::new();
        loop {
            if self.closes(mark, 1) {
                break;
            }
            if !self.inline(&mut inner) {
                let mut out = vec![Inline::Str(mark.to_string().repeat(3))];
                sequence::extend(&mut out, inner);
                return out;
            }
        }
        if self.closes(mark, 3) {
            self.close(3);
            vec![Inline::Strong(vec![Inline::Emph(inner)])]
        } else if self.closes(mark, 2) {
            self.close(2);
            self.single_emphasis(mark, vec![Inline::Strong(inner)])
        } else {
            self.close(1);
            self.double_emphasis(mark, vec![Inline::Emph(inner)])
        }
    }

    // Simple delimiters

    /// Content up to `close`, or `None` (with the position restored).
    fn delimited(
        &mut self,
        construct: Construct,
        close: &str,
        spaces: bool,
        allow_empty: bool,
    ) -> Option<Vec<Inline>> {
        let start = self.source.pos;
        if self.source.failed.contains(&(construct, start)) {
            return None;
        }
        let saved = self.checkpoint();
        let result = self.deeper(|parser| {
            let mut inlines = Vec::new();
            loop {
                let at = parser.source.pos;
                let blank = parser.peek().is_none_or(scan::is_space);
                if parser.rest().starts_with(close) && (allow_empty || !inlines.is_empty()) {
                    let raw = &parser.source.text[start..parser.source.pos];
                    if !spaces && has_blank(raw) {
                        return None;
                    }
                    parser.source.pos += close.len();
                    return Some(inlines);
                }
                if blank && !spaces || !parser.inline(&mut inlines) {
                    return None;
                }
                if blank && parser.rest().starts_with(close) {
                    // Spaces keep it open, but the end of a line does not, unless
                    // it is a line break.
                    let line_feed = parser.source.text[at..parser.source.pos].find('\n');
                    if line_feed.is_none_or(|spaces| spaces > 1) {
                        return None;
                    }
                }
            }
        });
        if result.is_none() {
            self.restore(saved);
            self.source.failed.insert((construct, start));
        }
        result
    }

    fn strikeout_or_subscript(&mut self, out: &mut Vec<Inline>) -> bool {
        let start = self.source.pos;
        let rest = self.rest();
        if self.ext.strikeout
            && let Some(after) = rest.strip_prefix("~~")
            && after.starts_with(|ch: char| !scan::is_space(ch) && ch != '~')
        {
            self.source.pos += 2;
            if let Some(inlines) = self.delimited(Construct::Strikeout, "~~", true, false) {
                sequence::push(out, Inline::Strikeout(sequence::trim(inlines)));
                return true;
            }
            self.source.pos = start;
        }
        if self.ext.subscript || self.ext.short_subsuperscripts {
            self.source.pos = start + 1;
            if self.ext.subscript
                && let Some(inlines) = self.delimited(Construct::Subscript, "~", false, true)
            {
                sequence::push(out, Inline::Subscript(inlines));
                return true;
            }
            if self.ext.short_subsuperscripts
                && let Some(text) = self.short_script()
            {
                sequence::push(out, Inline::Subscript(vec![Inline::Str(text)]));
                return true;
            }
            self.source.pos = start;
        }
        false
    }

    fn superscript(&mut self, out: &mut Vec<Inline>) -> bool {
        let start = self.source.pos;
        if self.ext.inline_notes && self.rest().starts_with("^[") && self.inline_note(out) {
            return true;
        }
        if self.ext.superscript || self.ext.short_subsuperscripts {
            self.source.pos = start + 1;
            if self.ext.superscript
                && let Some(inlines) = self.delimited(Construct::Superscript, "^", false, true)
            {
                sequence::push(out, Inline::Superscript(inlines));
                return true;
            }
            if self.ext.short_subsuperscripts
                && let Some(text) = self.short_script()
            {
                sequence::push(out, Inline::Superscript(vec![Inline::Str(text)]));
                return true;
            }
            self.source.pos = start;
        }
        false
    }

    /// The alphanumerics after an unclosed `^` or `~`.
    fn short_script(&mut self) -> Option<String> {
        let rest = self.rest();
        let length = rest.find(|ch| !is_word(ch)).unwrap_or(rest.len());
        let text = rest[..length].to_owned();
        self.source.pos += length;
        (length > 0).then_some(text)
    }

    fn mark(&mut self, out: &mut Vec<Inline>) -> bool {
        let start = self.source.pos;
        if !self.rest().starts_with("==")
            || self.rest()[2..].starts_with(|ch: char| scan::is_space(ch) || ch == '=')
        {
            return false;
        }
        self.source.pos += 2;
        if let Some(inlines) = self.delimited(Construct::Mark, "==", true, false) {
            let attr = Attr {
                classes: vec!["mark".into()],
                ..Attr::empty()
            };
            sequence::push(out, Inline::Span(attr, sequence::trim(inlines)));
            return true;
        }
        self.source.pos = start;
        false
    }

    fn inline_note(&mut self, out: &mut Vec<Inline>) -> bool {
        let start = self.source.pos + 1;
        let Some(close) = self.matching_bracket(start) else {
            return false;
        };
        self.note_number += 1;
        let number = self.note_number;
        self.source.pos = close + 1;
        let outer = std::mem::replace(&mut self.in_inline_note, true);
        let mut inlines = self.part_inlines(start + 1, close);
        self.in_inline_note = outer;
        renumber_citations(&mut inlines, number);
        sequence::push(out, Inline::Note(vec![Block::Para(inlines)]));
        true
    }

    // Code and math

    /// Content bounds and end of the code span at `at`.
    pub(super) fn code_span_at(&self, at: usize) -> Option<((usize, usize), usize)> {
        let run = self.source.backticks(at);
        let start = at + run;
        let limit = self.source.paragraph_end(start);
        let mut marks = self.source.code_marks.borrow_mut();
        let marks = match &mut *marks {
            Some(marks)
                if marks.limit == limit
                    && marks.from <= start
                    && marks.in_list_item == self.in_list_item =>
            {
                marks
            }
            marks => marks.insert(self.code_marks(start, limit)),
        };
        let runs = marks.runs.get(&run)?;
        let found = *runs.get(runs.partition_point(|found| *found < start))?;
        let next_break = marks.breaks.partition_point(|line_end| *line_end < start);
        if marks.breaks.get(next_break).is_some_and(|end| *end < found) {
            return None;
        }
        Some(((start, found), found + run))
    }

    fn code_marks(&self, from: usize, limit: usize) -> CodeMarks {
        let text = &self.source.text;
        let mut marks = CodeMarks {
            from,
            limit,
            in_list_item: self.in_list_item,
            runs: HashMap::new(),
            breaks: Vec::new(),
        };
        let mut search = from;
        while let Some(offset) = text[search..limit].find(['`', '\n']) {
            let found = search + offset;
            if text.as_bytes()[found] == b'\n' {
                let next = found + 1;
                if self.blank_at(next) || (self.in_list_item && self.list_start(next).is_some()) {
                    marks.breaks.push(found);
                }
                search = next;
                continue;
            }
            let length = scan::run(&text[found..], '`');
            marks.runs.entry(length).or_default().push(found);
            search = found + length;
        }
        marks
    }

    fn code_span(&mut self, out: &mut Vec<Inline>) -> bool {
        let Some(((start, close), end)) = self.code_span_at(self.source.pos) else {
            return false;
        };
        let code = self.source.text[start..close].replace('\n', " ");
        let code = code.trim_matches(scan::BLANK).to_owned();
        self.source.pos = end;
        if self.ext.raw_attribute
            && let Some((format, length)) = raw_attribute(self.rest())
        {
            self.source.pos += length;
            sequence::push(out, Inline::RawInline(format, code));
            return true;
        }
        let mut attr = Attr::empty();
        if self.ext.inline_code_attributes
            && let Some((parsed, length)) = attributes(self.rest(), self.ext.all_symbols_escapable)
        {
            attr = parsed;
            self.source.pos += length;
        }
        sequence::push(out, Inline::Code(attr, code));
        true
    }

    fn math(&self, source: &str) -> String {
        if self.ext.latex_macros {
            macros::expand(source, &self.macros)
        } else {
            source.to_owned()
        }
    }

    /// Kind, content bounds and end of dollar math at `at`.
    fn dollar_math_at(&self, at: usize) -> Option<(MathType, (usize, usize), usize)> {
        let text = &self.source.text;
        let limit = self.source.paragraph_end(at);
        let mut marks = self.source.dollar_marks.borrow_mut();
        let marks = match &mut *marks {
            Some(marks) if marks.limit == limit && marks.from <= at => marks,
            marks => marks.insert(DollarMarks::new(text, at, limit)),
        };
        if text[at..].starts_with("$$") {
            let start = at + 2;
            let close = marks.closing(at + 1)?.double?;
            return (close > start).then_some((MathType::DisplayMath, (start, close), close + 2));
        }
        let start = at + 1;
        if text[start..].starts_with(|ch: char| scan::is_space(ch) || ch == '$') {
            return None;
        }
        let close = marks.closing(at)?.single?;
        // Other spaces, such as a no-break space, can end it.
        if text[..close].ends_with([' ', '\t', '\n']) && !marks.follows_comment(close)
            || text[close + 1..].starts_with(|ch: char| ch.is_ascii_digit())
        {
            return None;
        }
        Some((MathType::InlineMath, (start, close), close + 1))
    }

    fn dollar_math(&mut self, out: &mut Vec<Inline>) -> bool {
        let Some((kind, (start, close), end)) = self.dollar_math_at(self.source.pos) else {
            return false;
        };
        let source = trim_math(&self.source.text[start..close]);
        let source = self.math(&source);
        self.source.pos = end;
        sequence::push(out, Inline::Math(kind, source));
        true
    }

    // Links, images, spans, notes, citations

    /// Position of the `]` that closes the `[` at `at`.
    pub(super) fn matching_bracket(&mut self, at: usize) -> Option<usize> {
        if !self.source.text[at..].starts_with('[') {
            return None;
        }
        let kind = usize::from(self.in_heading);
        let brackets = &mut self.source.brackets[kind];
        if let Some(close) = brackets.pairs.get(&at) {
            return *close;
        }
        if at >= brackets.searched_to {
            brackets.repeated = 0;
        } else if brackets.repeated == MAX_REPEATED_SEARCHES {
            return None;
        } else {
            brackets.repeated += 1;
        }
        let (pairs, end) = self.bracket_pairs(at);
        let brackets = &mut self.source.brackets[kind];
        brackets.searched_to = brackets.searched_to.max(end);
        brackets.pairs.extend(pairs);
        brackets.pairs[&at]
    }

    /// Pair the brackets from the one at `start` to where it closes or its
    /// paragraph ends, which is the second value. Ignore those inside code, math,
    /// tags, escapes and raw TeX.
    fn bracket_pairs(&self, start: usize) -> (HashMap<usize, Option<usize>>, usize) {
        let text = &self.source.text;
        let mut pairs = HashMap::new();
        let mut open = Vec::new();
        let mut at = start;
        while let Some(offset) = text[at..].find(['[', ']', '\\', '`', '$', '<', '\n']) {
            at += offset;
            match text.as_bytes()[at] {
                b'[' => {
                    pairs.insert(at, None);
                    open.push(at);
                }
                b']' => {
                    if let Some(start) = open.pop() {
                        pairs.insert(start, Some(at));
                    }
                    if open.is_empty() {
                        return (pairs, at + 1);
                    }
                }
                b'\n' => {
                    if !self.line_continues(at) {
                        return (pairs, at);
                    }
                }
                b'\\' => {
                    // Pandoc reads commands also in the address of a link.
                    if let Some(length) = self.tex_length(at) {
                        at += length;
                        continue;
                    }
                    at += 1 + text[at + 1..].chars().next().map_or(0, char::len_utf8);
                    continue;
                }
                b'`' => {
                    at = match self.code_span_at(at) {
                        Some((_, end)) => end,
                        None => at + self.source.backticks(at),
                    };
                    continue;
                }
                b'$' if self.ext.tex_math_dollars => {
                    if let Some((_, _, end)) = self.dollar_math_at(at) {
                        at = end;
                        continue;
                    }
                }
                b'<' => {
                    // A link holds no other, so its text can end in an address.
                    let tag = self.source.html_tag(at);
                    if let Some(tag) = tag.filter(|_| self.ext.raw_html || self.ext.native_spans) {
                        at += tag.length;
                        continue;
                    }
                }
                _ => {}
            }
            at += 1;
        }
        (pairs, text.len())
    }

    /// Where the raw TeX at `at` in a paragraph ends: its source, and what goes
    /// with it.
    pub(super) fn inline_tex(&self, at: usize) -> Option<(usize, usize)> {
        let rest = &self.source.text[at..];
        let (raw, consumed) = match self.source.environment_end(at) {
            Some(tex::EnvironmentEnd::Missing) => None,
            Some(tex::EnvironmentEnd::First(end)) => {
                tex::is_math_environment(rest).then_some((end - at, end - at))
            }
            _ => macros::inline_definition_length(rest)
                .map(|length| (length, length))
                .or_else(|| tex::markdown_inline_command(rest, self.source.searches_from(at))),
        }?;
        Some((at + raw, at + consumed))
    }

    /// Raw TeX that ends at `end`. If that is the end of the text, it has the line
    /// ends that Pandoc puts there.
    fn with_last_lines(&self, mut raw: String, end: usize) -> String {
        let text = &self.source.text;
        if let Origin::Input {
            line, last_line, ..
        } = self.source.origin
            && end == text.len()
            && raw.ends_with('\n')
        {
            let trimmed = raw.trim_end_matches('\n').len();
            let lines = text.trim_end_matches('\n').matches('\n').count();
            raw.truncate(trimmed);
            let added = (last_line - line).saturating_sub(lines);
            raw.extend(std::iter::repeat_n('\n', added));
        }
        raw
    }

    /// Length of the raw TeX command at `at` in a paragraph.
    fn tex_length(&self, at: usize) -> Option<usize> {
        let rest = &self.source.text[at..];
        if !self.ext.raw_tex || !rest[1..].starts_with(char::is_alphabetic) {
            return None;
        }
        self.inline_tex(at).map(|(end, _)| end - at)
    }

    /// Length of a construct at `at` whose text is not split at `|`.
    pub(super) fn opaque_length(&self, at: usize) -> Option<usize> {
        let rest = &self.source.text[at..];
        match rest.chars().next()? {
            '`' => Some(
                self.code_span_at(at)
                    .map_or_else(|| self.source.backticks(at), |(_, end)| end - at),
            ),
            '$' if self.ext.tex_math_dollars => self.dollar_math_at(at).map(|(_, _, end)| end - at),
            '<' if self.ext.raw_html => self.source.html_tag(at).map(|tag| tag.length),
            '\\' => {
                let escaped = rest[1..].chars().next()?;
                if escaped.is_alphanumeric() {
                    return self.tex_length(at);
                }
                self.is_escapable(escaped).then(|| 1 + escaped.len_utf8())
            }
            _ => None,
        }
    }

    fn bracket(&mut self, out: &mut Vec<Inline>) -> bool {
        let start = self.source.pos;
        if self.ext.footnotes
            && let Some((label, length)) = note_label(self.rest())
        {
            let label = label.to_owned();
            self.note_number += i64::from(!self.in_note);
            if self.in_note && self.links_allowed {
                self.used_notes.insert(label.clone());
            }
            if !self.in_note && !self.unresolved && self.has_footnote(&label) {
                self.source.pos += length;
                sequence::push(out, self.note_reference(&label));
            } else {
                self.source.pos += length;
                sequence::text(out, &format!("[^{label}]"));
            }
            return true;
        }
        if self.wikilink(false, out) {
            return true;
        }
        let Some(close) = self.matching_bracket(start) else {
            return false;
        };
        if self.ext.citations && self.citation_group(start, close, out) {
            return true;
        }
        if self.ext.bracketed_spans
            && let Some((attr, length)) = attributes(
                &self.source.text[close + 1..],
                self.ext.all_symbols_escapable,
            )
        {
            self.source.pos = close + 1 + length;
            let inlines = self.part_inlines(start + 1, close);
            sequence::push(out, styled_span(attr, inlines));
            return true;
        }
        self.links_allowed && self.link(start, close, false, out)
    }

    /// The blocks are filled in once every footnote is known.
    fn note_reference(&self, label: &str) -> Inline {
        Inline::Note(vec![Block::RawBlock(
            NOTE_MARKER.into(),
            format!("{} {label}", self.note_number),
        )])
    }

    fn image(&mut self, out: &mut Vec<Inline>) -> bool {
        if !self.rest().starts_with("![") {
            return false;
        }
        if self.wikilink(true, out) {
            return true;
        }
        let start = self.source.pos + 1;
        // A note after an exclamation mark, whether it is defined or not.
        if self.ext.footnotes && note_label(&self.source.text[start..]).is_some() {
            return false;
        }
        let Some(close) = self.matching_bracket(start) else {
            return false;
        };
        self.link(start, close, true, out)
    }

    /// Inline, reference or shortcut link whose label is `start..=close`.
    fn link(&mut self, start: usize, close: usize, image: bool, out: &mut Vec<Inline>) -> bool {
        let text = self.text();
        let label = &text[start + 1..close];
        let (attr, target, end) = if let Some((mut target, mut end)) = self.inline_target(close + 1)
        {
            target.url = self.rebased(target.url);
            let mut attr = Attr::empty();
            if self.ext.link_attributes
                && let Some((parsed, length)) =
                    attributes(&text[end..], self.ext.all_symbols_escapable)
            {
                attr = parsed;
                end += length;
            }
            (attr, target, end)
        } else {
            let mut end = close + 1;
            let mut key = label;
            let next = if self.ext.spaced_reference_links {
                self.skip_spaces_newline(end)
            } else {
                end
            };
            let mut shortcut = true;
            if text[next..].starts_with('[')
                && note_label(&text[next..]).is_none()
                && let Some(reference_close) = self.matching_bracket(next)
            {
                let reference = &text[next + 1..reference_close];
                if !reference.trim_matches(scan::BLANK).is_empty() {
                    key = reference;
                }
                end = reference_close + 1;
                shortcut = false;
            }
            if shortcut && !self.ext.shortcut_reference_links {
                return false;
            }
            let Some((mut attr, target)) = self.find_link(key) else {
                return self.unresolved(start, close, end, image, out);
            };
            if self.ext.link_attributes
                && let Some((parsed, length)) =
                    attributes(&text[end..], self.ext.all_symbols_escapable)
            {
                attr = parsed;
                end += length;
            }
            (attr, target, end)
        };
        self.source.pos = end;
        let outer = self.links_allowed;
        let saved_number = self.note_number;
        self.links_allowed &= image;
        let inlines = sequence::trim(self.part_inlines(start + 1, close));
        self.links_allowed = outer;
        if !image {
            self.note_number = saved_number;
        }
        sequence::push(
            out,
            if image {
                Inline::Image(attr, inlines, target)
            } else {
                Inline::Link(attr, inlines, target)
            },
        );
        self.source.last_word = usize::MAX;
        true
    }

    /// An undefined reference stays as text, with its label still parsed.
    fn unresolved(
        &mut self,
        start: usize,
        close: usize,
        end: usize,
        image: bool,
        out: &mut Vec<Inline>,
    ) -> bool {
        let text = self.text();
        if image {
            sequence::text(out, "!");
        }
        self.literal_label(start + 1, close, out);
        if end > close + 1 {
            let open = close + 1 + text[close + 1..].find('[').unwrap_or(0);
            if text[close + 1..open].starts_with(' ') {
                sequence::push(out, Inline::Space);
            }
            self.literal_label(open + 1, end - 1, out);
        }
        self.source.pos = end;
        self.source.last_word = usize::MAX;
        if self.ext.link_attributes
            && let Some((_, length)) = attributes(self.rest(), self.ext.all_symbols_escapable)
        {
            self.source.pos += length;
        }
        true
    }

    fn literal_label(&mut self, start: usize, end: usize, out: &mut Vec<Inline>) {
        sequence::text(out, "[");
        let label = self.part_inlines(start, end);
        sequence::extend(out, label);
        sequence::text(out, "]");
    }

    pub(super) fn literal_char(&self, at: usize, ch: char) -> (String, usize) {
        let rest = &self.source.text[at..];
        if ch == '\\'
            && let Some(next) = rest[1..].chars().next()
            && self.is_escapable(next)
        {
            return (next.to_string(), 1 + next.len_utf8());
        }
        if ch == '&'
            && let Some(decoded) = scan::character_reference(rest)
        {
            return decoded;
        }
        (ch.to_string(), ch.len_utf8())
    }

    /// `<url>` at `at`: the decoded text and the position after it.
    pub(super) fn angle_target(&self, at: usize) -> Option<(String, usize)> {
        let text = &self.source.text;
        let mut pos = at + 1;
        let mut url = String::new();
        loop {
            match text[pos..].chars().next()? {
                '>' => return Some((url, pos + 1)),
                '\n' if self.blank_at(pos + 1) => return None,
                '\n' => {
                    url.push(' ');
                    pos += 1;
                }
                ch => {
                    let (decoded, length) = self.literal_char(pos, ch);
                    url.push_str(&decoded);
                    pos += length;
                }
            }
        }
    }

    /// `(url "title")` at `at`.
    fn inline_target(&self, at: usize) -> Option<(Target, usize)> {
        let text = &self.source.text;
        if !text[at..].starts_with('(') || !self.source.closes_parenthesis(at) {
            return None;
        }
        let start = at + 1 + scan::spaces(&text[at + 1..]);
        let finish = |url: &str, mut pos: usize, validate_base64: bool| {
            let mut title = String::new();
            let gap = self.skip_spaces_newline(pos);
            if let Some((parsed, end)) = self.quoted_title(gap, 0) {
                title = parsed;
                pos = end;
            }
            pos += scan::spaces(&text[pos..]);
            if !text[pos..].starts_with(')') || (validate_base64 && invalid_base64_data_uri(url)) {
                return None;
            }
            let target = Target {
                url: scan::escape_uri(url.trim_end_matches(scan::BLANK)),
                title,
            };
            Some((target, pos + 1))
        };
        if text[start..].starts_with('<')
            && let Some((url, end)) = self.angle_target(start)
            && let Some(found) = finish(&url, end, false)
        {
            return Some(found);
        }
        let mut url = String::new();
        let mut pos = start;
        let mut parens = 0usize;
        loop {
            let ch = text[pos..].chars().next()?;
            match ch {
                '(' => parens += 1,
                ')' if parens == 0 => break,
                ')' => parens -= 1,
                ' ' | '\n' => {
                    let next = self.skip_spaces_newline(pos);
                    if text[next..].starts_with('\n') {
                        return None;
                    }
                    if parens == 0
                        && text[next..].starts_with(['"', '\''])
                        && let Some(found) = finish(&url, pos, true)
                    {
                        return Some(found);
                    }
                    if !text[next..].starts_with(')') {
                        url.push(' ');
                    }
                    pos = next;
                    continue;
                }
                _ => {}
            }
            let (decoded, length) = self.literal_char(pos, ch);
            url.push_str(&decoded);
            pos += length;
        }
        finish(&url, pos, true)
    }

    /// A quoted title at `at`; quotes of the same kind may nest when closed.
    pub(super) fn quoted_title(&self, at: usize, depth: usize) -> Option<(String, usize)> {
        let text = &self.source.text;
        let quote = text[at..]
            .chars()
            .next()
            .filter(|ch| matches!(ch, '"' | '\''))?;
        let mut pos = at + 1;
        if depth > 16 || text[pos..].starts_with(' ') {
            return None;
        }
        let mut title = String::new();
        loop {
            let ch = text[pos..].chars().next()?;
            if ch == quote {
                let after = text[pos + 1..].chars().next();
                if !after.is_some_and(is_word) {
                    let words: Vec<&str> = title.split_whitespace().collect();
                    return Some((words.join(" "), pos + 1));
                }
                let (nested, end) = self.quoted_title(pos, depth + 1)?;
                title.push(quote);
                title.push_str(&nested);
                title.push(quote);
                pos = end;
            } else if ch == '\n' {
                if self.blank_at(pos + 1) {
                    return None;
                }
                title.push(' ');
                pos += 1;
            } else {
                let (decoded, length) = self.literal_char(pos, ch);
                title.push_str(&decoded);
                pos += length;
            }
        }
    }

    fn wikilink(&mut self, image: bool, out: &mut Vec<Inline>) -> bool {
        let after = self.ext.wikilinks_title_after_pipe;
        let open = if image { "![[" } else { "[[" };
        if !(after || self.ext.wikilinks_title_before_pipe) || !self.rest().starts_with(open) {
            return false;
        }
        let rest = &self.rest()[open.len()..];
        let Some(length) = rest.find("]]") else {
            return false;
        };
        let body = &rest[..length];
        if body.is_empty() || body.contains(['\n', '[', ']']) {
            return false;
        }
        let (url, title) = match body.split_once('|') {
            None => (body, body),
            Some((url, title)) if after => (url, title),
            Some((title, url)) => (url, title),
        };
        let attr = Attr {
            classes: vec!["wikilink".into()],
            ..Attr::empty()
        };
        let target = Target {
            url: url.to_owned(),
            title: String::new(),
        };
        let kind = if image { Inline::Image } else { Inline::Link };
        let link = kind(attr, text_inlines(title), target);
        self.source.pos += open.len() + length + 2;
        sequence::push(out, link);
        true
    }

    // Citations

    /// A citation key at `at`, after its `@`: the key and end position.
    fn citation_key(&self, at: usize) -> Option<(String, usize)> {
        let rest = &self.source.text[at..];
        if let Some(body) = rest.strip_prefix('{') {
            let mut depth = 1usize;
            for (index, ch) in body.char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            return (index > 0)
                                .then(|| (body[..index].to_owned(), at + 1 + index + 1));
                        }
                    }
                    ch if scan::is_space(ch) => return None,
                    _ => {}
                }
            }
            return None;
        }
        let first = rest.chars().next()?;
        if !(is_word(first) || matches!(first, '_' | '*')) {
            return None;
        }
        let mut length = first.len_utf8();
        while let Some(ch) = rest[length..].chars().next() {
            let next = length + ch.len_utf8();
            let joins = ":.#$%&-+?<>~/".contains(ch)
                && (rest[next..].starts_with(|ch: char| is_word(ch) || ch == '_')
                    || (matches!(ch, ':' | '/') && rest[next..].starts_with('/')));
            if is_word(ch) || ch == '_' || joins {
                length = next;
            } else {
                break;
            }
        }
        Some((rest[..length].to_owned(), at + length))
    }

    fn at_sign(&mut self, out: &mut Vec<Inline>) -> bool {
        let start = self.source.pos;
        if self.source.last_word == start {
            return false;
        }
        if self.ext.example_lists {
            let rest = &self.rest()[1..];
            let length = rest
                .find(|ch: char| !(is_word(ch) || matches!(ch, '-' | '_')))
                .unwrap_or(rest.len());
            if length > 0 && !self.unresolved {
                let label = rest[..length].to_owned();
                let forward = !self.defined.examples.contains_key(&label);
                // Before the example, a bracket after the key makes it a citation.
                let next = self.skip_spaces_newline(start + 1 + length);
                let cites = self.ext.citations && forward && self.text()[next..].starts_with('[');
                if let Some(number) = self.definitions().examples.get(&label).copied()
                    && !cites
                {
                    self.source.pos += 1 + length;
                    self.note_number +=
                        i64::from(self.ext.citations && forward && !self.in_inline_note);
                    sequence::text(out, &number.to_string());
                    return true;
                }
                self.incomplete = true;
            }
        }
        self.ext.citations && self.textual_citation(start, CitationMode::AuthorInText, out)
    }

    fn suppressed_author(&mut self, out: &mut Vec<Inline>) -> bool {
        self.rest().starts_with("-@")
            && self.source.last_word != self.source.pos
            && self.textual_citation(self.source.pos + 1, CitationMode::SuppressAuthor, out)
    }

    fn textual_citation(&mut self, at: usize, mode: CitationMode, out: &mut Vec<Inline>) -> bool {
        let Some((id, end)) = self.citation_key(at + 1) else {
            return false;
        };
        let text = self.text();
        // A bracketed locator or further citations may follow the key.
        let open = self.skip_spaces_newline(end);
        let bracket = (text[open..].starts_with('[') && note_label(&text[open..]).is_none())
            .then(|| self.matching_bracket(open))
            .flatten()
            .filter(|close| !self.is_link_tail(close + 1));
        // As in Pandoc, they count as a kind of shortcut reference.
        if bracket.is_some() && !self.ext.shortcut_reference_links {
            return false;
        }
        self.note_number += i64::from(!self.in_inline_note);
        let number = self.note_number;
        let mut citations = vec![Citation {
            id,
            mode,
            prefix: Vec::new(),
            suffix: Vec::new(),
            note_number: number,
            hash: 0,
        }];
        let mut fallback = vec![Inline::Str(format!("@{}", citations[0].id))];
        self.source.pos = end;
        if let Some(close) = bracket {
            // The text as written follows the key when the bracket belongs to it.
            let gap = if text[end..open].contains('\n') {
                Inline::SoftBreak
            } else {
                Inline::Space
            };
            let body = &text[open + 1..close];
            let bare = body.trim_start_matches(scan::BLANK);
            let (suffix, rest) = split_first_citation(body);
            let has_link = self.find_known_link(body);
            if !has_link && bare.is_empty() {
                sequence::push(&mut fallback, gap);
                let shown = self.citation_text(&text[open..=close]);
                sequence::extend(&mut fallback, shown);
                self.source.pos = close + 1;
            } else if !has_link {
                let saved = self.checkpoint();
                let more = self.citation_list(body).or_else(|| {
                    self.restore(saved);
                    self.citation_depth += 1;
                    let suffix = sequence::trim(self.nested_inlines(suffix.to_owned()));
                    self.citation_depth -= 1;
                    let more = match rest {
                        Some(rest) => self.citation_list(rest)?,
                        None => Vec::new(),
                    };
                    citations[0].suffix = suffix;
                    Some(more)
                });
                match more {
                    Some(more) => {
                        // Notes in the locator do not count for what follows.
                        self.note_number = number;
                        citations.extend(more);
                        sequence::push(&mut fallback, gap);
                        let shown = self.citation_text(&text[open..=close]);
                        sequence::extend(&mut fallback, shown);
                        self.source.pos = close + 1;
                    }
                    None => self.restore(saved),
                }
            }
        }
        sequence::push(out, Inline::Cite(citations, fallback));
        true
    }

    fn find_known_link(&self, label: &str) -> bool {
        let key = scan::normalize_label(label);
        let known = self.definitions();
        known.links.contains_key(&key)
            || (self.ext.implicit_header_references && known.headings.contains_key(&key))
    }

    /// Whether a link target, reference or span attributes follow a bracket.
    fn is_link_tail(&mut self, at: usize) -> bool {
        let text = self.text();
        self.inline_target(at).is_some()
            || (self.ext.bracketed_spans
                && attributes(&text[at..], self.ext.all_symbols_escapable).is_some())
            || (text[at..].starts_with('[')
                && note_label(&text[at..]).is_none()
                && self.matching_bracket(at).is_some())
    }

    fn citation_group(&mut self, start: usize, close: usize, out: &mut Vec<Inline>) -> bool {
        let text = self.text();
        let body = &text[start + 1..close];
        if !body.contains('@') || self.is_link_tail(close + 1) {
            return false;
        }
        let saved = self.checkpoint();
        self.note_number += i64::from(!self.in_inline_note);
        let Some(citations) = self.citation_list(body) else {
            self.restore(saved);
            return false;
        };
        self.source.pos = close + 1;
        let fallback = self.citation_text(&text[start..=close]);
        sequence::push(out, Inline::Cite(citations, fallback));
        true
    }

    /// The text of a citation as it was written.
    fn citation_text(&mut self, text: &str) -> Vec<Inline> {
        if self.citation_depth > 0 {
            self.nested_citations = self.nested_citations.saturating_add(text.len());
            if self.nested_citations > super::MAX_NESTED_CITATIONS {
                self.fail(
                    self.source.pos,
                    "citations inside citations repeat more than 8 MiB of text".into(),
                );
                return Vec::new();
            }
        }
        text_inlines(text)
    }

    /// `prefix @key suffix; ...`; every part must contain a key.
    fn citation_list(&mut self, body: &str) -> Option<Vec<Citation>> {
        self.citation_depth += 1;
        let citations = self.citation_parts(body);
        self.citation_depth -= 1;
        citations
    }

    fn citation_parts(&mut self, body: &str) -> Option<Vec<Citation>> {
        let mut citations = Vec::new();
        for part in split_citations(body) {
            let (at, suppressed) = self.find_key(part)?;
            let mode = if suppressed {
                CitationMode::SuppressAuthor
            } else {
                CitationMode::NormalCitation
            };
            let mut prefix = &part[..at - usize::from(suppressed)];
            let word_end = prefix.trim_end_matches([' ', '\t']);
            let is_spaced = self.ext.smart && word_end.len() < prefix.len();
            let ends_in = |word: Option<&str>| word.is_some_and(|word| self.is_abbreviation(word));
            let abbreviated = is_spaced && ends_in(word_end.split_whitespace().next_back());
            if is_spaced && ends_in(word_end.rsplit(|ch| !is_word(ch) && ch != '.').next()) {
                prefix = word_end;
            }
            let prefix = prefix.to_owned();
            // A space after an abbreviation only stays before the label of an
            // example.
            let keeps_space = abbreviated && !self.names_source(&part[at..]);
            let (id, end) = self.nested(part.to_owned(), Origin::Unknown, |parser| {
                parser.citation_key(at + 1)
            })?;
            let mut prefix = sequence::trim(self.nested_inlines(prefix));
            if keeps_space {
                sequence::text(&mut prefix, "\u{a0}");
            }
            let suffix = part[end..].to_owned();
            let spaced = suffix.starts_with(scan::is_space);
            let mut suffix_inlines = self.nested_inlines(suffix);
            suffix_inlines = sequence::trim(suffix_inlines);
            if spaced && !suffix_inlines.is_empty() {
                suffix_inlines.insert(0, Inline::Space);
            }
            citations.push(Citation {
                id,
                mode,
                prefix,
                suffix: suffix_inlines,
                // Notes and citations in the affixes count first.
                note_number: self.note_number,
                hash: 0,
            });
        }
        (!citations.is_empty()).then_some(citations)
    }

    /// First `@key` outside brackets that starts a word: its offset, and
    /// whether `-` precedes.
    fn find_key(&self, part: &str) -> Option<(usize, bool)> {
        let mut depth = 0i32;
        let mut looked = 0;
        part.match_indices('@').find_map(|(at, _)| {
            for bracket in part[looked..at].bytes() {
                depth += i32::from(bracket == b'[') - i32::from(bracket == b']');
            }
            looked = at;
            if depth > 0 {
                return None;
            }
            let suppressed = part[..at].ends_with('-');
            let before = part[..at - usize::from(suppressed)].chars().next_back();
            let next = part[at + 1..].chars().next()?;
            (!before.is_some_and(is_word) && (is_word(next) || matches!(next, '_' | '{' | '*')))
                .then_some((at, suppressed))
        })
    }

    // HTML, autolinks, URIs, emoji

    fn autolink(&self, at: usize) -> Option<(Inline, usize)> {
        self.source.unbroken(at).last_angle?;
        autolink(&self.source.text[at..])
    }

    fn angle(&mut self, out: &mut Vec<Inline>) -> bool {
        if self.links_allowed
            && let Some((link, length)) = self.autolink(self.source.pos)
        {
            let mut link = link;
            self.source.pos += length;
            if self.ext.link_attributes
                && let Some((parsed, length)) =
                    attributes(self.rest(), self.ext.all_symbols_escapable)
            {
                if let Inline::Link(attr, _, _) = &mut link {
                    *attr = parsed;
                }
                self.source.pos += length;
            }
            sequence::push(out, link);
            return true;
        }
        let Some(tag) = self.source.html_tag(self.source.pos) else {
            return false;
        };
        let start = self.source.pos;
        if self.ext.native_spans && tag.is_open("span") && !tag.self_closing {
            self.source.pos += tag.length;
            if !self.source.failed.contains(&(Construct::Span, start)) {
                let saved = self.checkpoint();
                let content = self.deeper(|parser| {
                    let mut inlines = Vec::new();
                    loop {
                        if parser.rest().starts_with("</")
                            && let Some(close) = parser.source.html_tag(parser.source.pos)
                            && close.is_close("span")
                        {
                            parser.source.pos += close.length;
                            return Some(inlines);
                        }
                        if !parser.inline(&mut inlines) {
                            return None;
                        }
                    }
                });
                if let Some(inlines) = content {
                    sequence::push(out, styled_span(html_attr(tag), inlines));
                    return true;
                }
                self.restore(saved);
                self.source.failed.insert((Construct::Span, start));
            }
            self.source.pos = start;
        }
        if !self.ext.raw_html {
            return false;
        }
        if (self.ext.markdown_in_html_blocks || self.ext.markdown_attribute)
            // The end of a script can be part of a paragraph.
            && (!tag.is_inline() && !tag.is_close("script") || self.closes_html_block(start))
        {
            return false;
        }
        self.source.pos += tag.length;
        if tag.kind == TagKind::Comment && self.options.reading.strip_comments {
            return true;
        }
        let raw = self.source.text[start..start + tag.length].to_owned();
        sequence::push(out, Inline::RawInline("html".into(), raw));
        true
    }

    fn bare_uri(&mut self, out: &mut Vec<Inline>) -> bool {
        if !self.links_allowed || self.source.last_word == self.source.pos {
            return false;
        }
        let unbroken = self.source.unbroken(self.source.pos);
        let line = &self.source.text[unbroken.start..unbroken.end];
        if unbroken.last_at_sign.is_some()
            && let Some(length) = email_length(line)
        {
            let link = uri_link(
                "email",
                &line[..length],
                scan::escape_uri(&format!("mailto:{}", &line[..length])),
            );
            self.source.pos += length;
            sequence::push(out, link);
            return true;
        }
        let has_scheme = |line: &str| {
            line.trim_start_matches(|ch: char| ch.is_ascii_alphanumeric() || "+-.".contains(ch))
                .starts_with(':')
        };
        if unbroken.last_colon.is_none() || !has_scheme(line) {
            return false;
        }
        let characters: Vec<char> = line.chars().collect();
        let Some(found) = crate::creole::uri::parse(&characters, 0) else {
            return false;
        };
        self.source.pos += found.original.len();
        let label = scan::decode_references(&found.original);
        let target = scan::escape_uri(&label);
        sequence::push(out, uri_link("uri", &label, target));
        true
    }

    fn emoji(&mut self, out: &mut Vec<Inline>) -> bool {
        let rest = &self.rest()[1..];
        let Some(length) = rest.find(':') else {
            return false;
        };
        let name = &rest[..length];
        let Ok(index) = EMOJI.binary_search_by(|(alias, _)| (*alias).cmp(name)) else {
            return false;
        };
        let attr = Attr {
            identifier: String::new(),
            classes: vec!["emoji".into()],
            key_values: vec![("data-emoji".into(), name.to_owned())],
        };
        self.source.pos += length + 2;
        sequence::push(
            out,
            Inline::Span(attr, vec![Inline::Str(EMOJI[index].1.into())]),
        );
        true
    }

    // Backslashes

    fn is_escapable(&self, ch: char) -> bool {
        if self.ext.all_symbols_escapable {
            !is_word(ch) && ch != '\n'
        } else {
            super::attributes::BASIC_ESCAPABLE.contains(ch)
                || (self.ext.angle_brackets_escapable && matches!(ch, '<' | '~' | '"'))
        }
    }

    fn backslash(&mut self, out: &mut Vec<Inline>) -> bool {
        if self.backslash_math(out) {
            return true;
        }
        let rest = self.rest();
        let next = rest[1..].chars().next();
        if next == Some('\n') && self.ext.escaped_line_breaks {
            self.source.pos += 1;
            sequence::push(out, Inline::LineBreak);
            return true;
        }
        if let Some(ch) = next.filter(|ch| self.is_escapable(*ch)) {
            self.source.pos += 1 + ch.len_utf8();
            let ch = if ch == ' ' { '\u{a0}' } else { ch };
            let mut buffer = [0; 4];
            sequence::text(out, ch.encode_utf8(&mut buffer));
            return true;
        }
        let environment = self.source.environment_end(self.source.pos);
        if self.ext.raw_tex && environment != Some(tex::EnvironmentEnd::Missing) {
            let start = self.source.pos;
            if let Some((raw_end, end)) = self.inline_tex(start) {
                let text = self.text();
                let raw = if self.ext.latex_macros {
                    self.expand_code(&text[start..raw_end], start)
                } else {
                    // Only the reading of macros drops the line feed after options.
                    self.unexpanded_code(&text[start..end], start)
                };
                let raw = self.with_last_lines(raw, end);
                if macros::is_unfinished_definition(&raw) {
                    self.source.pos = start + 1;
                    sequence::text(out, "\\");
                    return true;
                }
                self.source.pos = end;
                sequence::push(out, Inline::RawInline("tex".into(), raw));
                return true;
            }
            if self.source.tex_blocks(self.source.pos).is_some() {
                return false;
            }
        }
        self.source.pos += 1;
        sequence::text(out, "\\");
        true
    }

    /// `\(..\)`, `\[..\]` and their doubled-backslash forms.
    fn backslash_math(&mut self, out: &mut Vec<Inline>) -> bool {
        let rest = self.rest();
        // Three are as good as more.
        let slashes = rest
            .bytes()
            .take(3)
            .take_while(|byte| *byte == b'\\')
            .count();
        let enabled = match slashes {
            1 => self.ext.tex_math_single_backslash,
            2 => self.ext.tex_math_double_backslash,
            _ => false,
        };
        if !enabled {
            return false;
        }
        let (kind, close) = match (rest[slashes..].chars().next(), slashes) {
            (Some('('), 1) => (MathType::InlineMath, "\\)"),
            (Some('('), _) => (MathType::InlineMath, "\\\\)"),
            (Some('['), 1) => (MathType::DisplayMath, "\\]"),
            (Some('['), _) => (MathType::DisplayMath, "\\\\]"),
            _ => return false,
        };
        let start = self.source.pos + slashes + 1;
        let limit = self.source.paragraph_end(start);
        let Some(end) = self
            .source
            .next_mark(close, start)
            .filter(|end| end + close.len() <= limit)
        else {
            return false;
        };
        let source = trim_math(&self.source.text[start..end]);
        let source = self.math(&source);
        self.source.pos = end + close.len();
        sequence::push(out, Inline::Math(kind, source));
        true
    }
}

/// Whether `text` contains white space that is not escaped.
fn has_blank(text: &str) -> bool {
    let mut escaped = false;
    text.chars().any(|ch| {
        let blank = scan::is_space(ch) && !escaped;
        escaped = ch == '\\' && !escaped;
        blank
    })
}

fn trim_math(source: &str) -> String {
    let trimmed = source.trim_start_matches(scan::BLANK);
    let end = trimmed.trim_end_matches(scan::BLANK);
    // An escaped trailing space is part of the formula.
    if end.ends_with('\\') && !end.ends_with("\\\\") && end.len() < trimmed.len() {
        trimmed[..=end.len()].to_owned()
    } else {
        end.to_owned()
    }
}

/// Words and blanks of `text` without interpreting any markup.
pub(super) fn text_inlines(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let blank = text[at..].len() - text[at..].trim_start_matches(scan::BLANK).len();
        if blank > 0 {
            let newline = text[at..at + blank].contains('\n');
            sequence::push(
                &mut out,
                if newline {
                    Inline::SoftBreak
                } else {
                    Inline::Space
                },
            );
            at += blank;
            continue;
        }
        let length = text[at..].find(scan::BLANK).unwrap_or(text.len() - at);
        sequence::text(&mut out, &text[at..at + length]);
        at += length;
    }
    out
}

/// Split at `;` outside brackets and braces.
fn split_citations(body: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0i32;
    let mut escaped = false;
    for (index, ch) in body.char_indices() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            ';' if depth <= 0 => {
                parts.push(&body[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&body[start..]);
    parts
}

fn split_first_citation(body: &str) -> (&str, Option<&str>) {
    let first = split_citations(body)[0];
    (first, body.get(first.len() + 1..))
}

/// `<uri>` or `<address@host>`: the link and the source length.
fn autolink(text: &str) -> Option<(Inline, usize)> {
    if !text[1..].starts_with(is_word) {
        return None;
    }
    let end = text.find(|ch: char| ch == '>' || scan::is_space(ch))?;
    let body = &text[1..end];
    let length = end + 1;
    if !text[end..].starts_with('>') {
        return None;
    }
    let characters: Vec<char> = body.chars().collect();
    if crate::creole::uri::parse(&characters, 0).is_none() {
        let (local, domain) = body.rsplit_once('@')?;
        let valid = body.starts_with(is_word)
            && !local.ends_with('.')
            && local
                .chars()
                .all(|ch| is_word(ch) || "!\"#$%&'*+-/=?^_{|}~;.@".contains(ch))
            && domain.split('.').all(|label| {
                !label.is_empty()
                    && !label.ends_with('-')
                    && label
                        .chars()
                        .all(|ch| is_word(ch) || matches!(ch, '-' | '\\'))
            });
        return valid.then(|| {
            let target = scan::escape_uri(&format!("mailto:{body}"));
            (uri_link("email", body, target), length)
        });
    }
    let label = scan::decode_references(body);
    let target = scan::escape_uri(&label);
    Some((uri_link("uri", &label, target), length))
}

/// Length of the bare e-mail address at the start of `text`.
fn email_length(text: &str) -> Option<usize> {
    let (local, domain) = text.split_once('@')?;
    let valid = local.split('.').all(|word| {
        word.starts_with(is_word)
            && word
                .chars()
                .all(|ch| is_word(ch) || "!\"#$%&'*+-/=?^_{|}~;".contains(ch))
    });
    let mut length = 0;
    while let Some(ch) = domain[length..].chars().next() {
        let next = domain[length + ch.len_utf8()..].chars().next();
        if !(is_word(ch) || (matches!(ch, '-' | '.') && next.is_none_or(is_word))) {
            break;
        }
        length += ch.len_utf8();
    }
    let domain = domain[..length].trim_end_matches('.');
    (valid && !domain.is_empty()).then(|| local.len() + 1 + domain.len())
}

fn uri_link(class: &str, label: &str, url: String) -> Inline {
    Inline::Link(
        Attr {
            classes: vec![class.into()],
            ..Attr::empty()
        },
        vec![Inline::Str(label.to_owned())],
        Target {
            url,
            title: String::new(),
        },
    )
}

/// Classes that name a text style become that style; other attributes stay on
/// a surrounding span.
fn styled_span(mut attr: Attr, inlines: Vec<Inline>) -> Inline {
    let mut take_class = |names: &[&str]| {
        let before = attr.classes.len();
        attr.classes
            .retain(|class| !names.contains(&class.as_str()));
        attr.classes.len() < before
    };
    let mut inner = if take_class(&["smallcaps"]) {
        Inline::SmallCaps(inlines)
    } else if take_class(&["ul", "underline"]) {
        Inline::Underline(inlines)
    } else {
        Inline::Span(Attr::empty(), inlines)
    };
    if let Inline::Span(_, inlines) = &mut inner
        && attr.key_values.len() == 1
        && attr.key_values[0].0 == "style"
        && attr.key_values[0]
            .1
            .to_ascii_lowercase()
            .replace(' ', "")
            .trim_end_matches(';')
            == "font-variant:small-caps"
    {
        attr.key_values.clear();
        inner = Inline::SmallCaps(std::mem::take(inlines));
    }
    match inner {
        Inline::Span(_, inlines) => Inline::Span(attr, inlines),
        styled if attr == Attr::empty() => styled,
        styled => Inline::Span(attr, vec![styled]),
    }
}

/// Citations inside a note take the note's number.
pub(super) fn renumber_citations(inlines: &mut [Inline], number: i64) {
    for inline in inlines {
        match inline {
            Inline::Cite(citations, _) => {
                for citation in citations {
                    citation.note_number = number;
                }
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => renumber_citations(children, number),
            _ => {}
        }
    }
}
