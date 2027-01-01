//! Block-level dispatch and every block except lists and tables.
use super::attributes::{add_key_value, attributes, raw_attribute};
use super::inlines::text_inlines;
use super::scan::{self, Tag, TagKind};
use super::{Footnote, LinkTarget, Parser, sequence, tex};
use folio_core::model::{Attr, Block, Caption, Inline, Target};

/// An opening code fence that has a matching closing fence.
pub(super) struct CodeFence {
    content: usize,
    close: usize,
    end: usize,
    indent: usize,
    info: FenceInfo,
}

enum FenceInfo {
    Code(Attr),
    Raw(String),
}

impl Parser<'_> {
    pub(super) fn blocks(&mut self) -> Vec<Block> {
        self.blocks_until(|_| false)
    }

    /// Parse blocks until the end of the text or until `stop` holds.
    pub(super) fn blocks_until(&mut self, stop: impl Fn(&Self) -> bool) -> Vec<Block> {
        let mut blocks = Vec::new();
        loop {
            self.source.pos = self.skip_blank_lines(self.source.pos);
            if self.at_end() || self.error.is_some() || stop(self) {
                return blocks;
            }
            let before = self.source.pos;
            self.block(&mut blocks);
            if self.source.pos == before {
                self.literal_character(&mut blocks);
            }
        }
    }

    /// Guarantees progress when no construct accepts the current character.
    fn literal_character(&mut self, blocks: &mut Vec<Block>) {
        if let Some(ch) = self.peek() {
            self.source.pos += ch.len_utf8();
            if !scan::is_space(ch) {
                blocks.push(Block::Plain(vec![Inline::Str(ch.to_string())]));
            }
        }
    }

    fn block(&mut self, out: &mut Vec<Block>) {
        let indent = scan::spaces(self.rest());
        let first = self.source.text[self.source.pos + indent..].chars().next();
        if self.ext.literate_haskell && indent == 0 && self.literate_code(out) {
            return;
        }
        let nonindent = self.after_indent(self.source.pos).is_none();
        if nonindent && matches!(first, Some('`' | '~')) && self.code_block(out) {
            return;
        }
        if indent == 0 && first == Some('-') && self.ext.yaml_metadata_block && self.yaml_block() {
            return;
        }
        if nonindent && first == Some('>') && self.ext.alerts && self.alert(out) {
            return;
        }
        if nonindent && matches!(first, Some('*' | '-' | '+')) && self.bullet_list(out) {
            return;
        }
        if first == Some('<') && indent == 0 && self.native_div(out) {
            return;
        }
        if first == Some(':') && indent == 0 && self.ext.fenced_divs && self.fenced_div(out) {
            return;
        }
        if self.heading(out) {
            return;
        }
        if first == Some('<') && indent == 0 && self.html_block(out) {
            return;
        }
        if self.table(out) {
            return;
        }
        if !nonindent && self.indented_code(out) {
            return;
        }
        if first == Some('\\') && self.ext.raw_tex && self.tex_block(out) {
            return;
        }
        if first == Some('|') && indent == 0 && self.ext.line_blocks && self.line_block(out) {
            return;
        }
        if nonindent && first == Some('>') {
            self.block_quote(out);
            return;
        }
        if matches!(first, Some('*' | '-' | '_'))
            && self.is_rule(self.source.pos)
            && self.is_ended(self.source.pos)
        {
            self.source.pos = self.next_line(self.source.pos);
            out.push(Block::HorizontalRule);
            return;
        }
        if nonindent && self.ordered_list(out) {
            return;
        }
        if self.ext.definition_lists && self.definition_list(out) {
            return;
        }
        if nonindent && first == Some('[') && self.is_ended(self.source.pos) {
            if self.ext.footnotes && self.footnote_definition() {
                return;
            }
            if self.link_definition() {
                return;
            }
        }
        if first == Some('*') && indent == 0 && self.ext.abbreviations && self.abbreviation() {
            return;
        }
        self.paragraph(out);
    }

    // Paragraphs

    fn paragraph(&mut self, out: &mut Vec<Block>) {
        let start = self.source.pos;
        let mut inlines = Vec::new();
        while self.inline(&mut inlines) {}
        if self.source.pos == start {
            return;
        }
        let mut inlines = sequence::trim(inlines);
        let mut paragraph = false;
        if self.rest().starts_with('\n') {
            let next = self.source.pos + 1;
            if self.blank_at(next) {
                paragraph = true;
                self.source.pos = self.skip_blank_lines(next);
            } else if self.interrupts_paragraph(next) {
                paragraph = true;
                self.source.pos = next;
            } else {
                self.source.pos = next;
            }
        }
        if inlines.is_empty() {
            return;
        }
        if self.ext.implicit_figures
            && let [Inline::Image(attr, alt, _)] = inlines.as_mut_slice()
            && !alt.is_empty()
        {
            let caption = Caption {
                short: None,
                long: vec![Block::Plain(alt.clone())],
            };
            if let Some((_, given)) = attr.key_values.iter().find(|(key, _)| key == "alt") {
                *alt = text_inlines(given);
                attr.key_values.retain(|(key, _)| key != "alt");
            }
            let attr = Attr {
                identifier: std::mem::take(&mut attr.identifier),
                ..Attr::empty()
            };
            out.push(Block::Figure(attr, caption, vec![Block::Plain(inlines)]));
        } else if paragraph {
            out.push(Block::Para(inlines));
        } else {
            out.push(Block::Plain(inlines));
        }
    }

    /// Whether the block starting at `at` turns the preceding text into a
    /// paragraph even without a blank line.
    fn interrupts_paragraph(&self, at: usize) -> bool {
        (!self.ext.blank_before_blockquote && self.is_quote(at))
            || (self.ext.backtick_code_blocks
                && self.source.text[at..].starts_with('`')
                && self.code_fence(at).is_some())
            || (!self.ext.blank_before_header
                && (self.source.text[at..].starts_with(self.atx_mark())
                    && (self.ext.lists_without_preceding_blankline
                        || self.atx_level(at).is_some())
                    || !self.blank_at(at) && self.setext_underline(at).is_some()))
            || (self.ext.lists_without_preceding_blankline
                && !self.in_list_item
                && (self.list_start(at).is_some() || self.closes_html_block(at)))
            || (self.ext.native_divs
                && self.html_block.as_deref() == Some("div")
                && self.closes_html_block(at))
            || (self.ext.fenced_divs && self.div_level > 0 && self.div_fence_end(at).is_some())
    }

    /// Whether the line feed at `at` continues the current paragraph.
    pub(super) fn line_continues(&self, at: usize) -> bool {
        if self.in_heading {
            return false;
        }
        let next = at + 1;
        if next >= self.source.text.len() {
            return true;
        }
        let line = &self.source.text[next..];
        !(self.blank_at(next)
            || ((self.in_list_item || self.ext.lists_without_preceding_blankline)
                && self.list_start(next).is_some())
            || (!self.ext.blank_before_blockquote && self.is_quote(next))
            || (!self.ext.blank_before_header && line.starts_with(self.atx_mark()))
            || (self.ext.backtick_code_blocks
                && line.starts_with('`')
                && self.code_fence(next).is_some())
            || self.closes_container(next))
    }

    pub(super) fn closes_container(&self, at: usize) -> bool {
        self.closes_html_block(at) || self.closes_fenced_div(at)
    }

    fn closes_fenced_div(&self, at: usize) -> bool {
        self.ext.fenced_divs && self.div_level > 0 && self.div_fence_end(at).is_some()
    }

    pub(super) fn closes_html_block(&self, at: usize) -> bool {
        self.html_block.as_deref().is_some_and(|name| {
            self.source.text[at..].starts_with("</")
                && self
                    .source
                    .html_tag(at)
                    .is_some_and(|tag| tag.is_close(name))
        })
    }

    // Code

    pub(super) fn code_fence(&self, at: usize) -> Option<CodeFence> {
        let text = &self.source.text;
        let indent = scan::spaces(&text[at..]);
        if indent >= self.options.tab_stop {
            return None;
        }
        let mut pos = at + indent;
        let fence = text[pos..].chars().next()?;
        if !(fence == '~' && self.ext.fenced_code_blocks
            || fence == '`' && self.ext.backtick_code_blocks)
        {
            return None;
        }
        let size = text[pos..].chars().take_while(|ch| *ch == fence).count();
        if size < 3 {
            return None;
        }
        pos += size;
        let (info, info_end) = self.fence_info(pos)?;
        let content = (self.line_end(info_end) + 1).min(text.len());
        if self
            .source
            .unclosed_code
            .get(&(fence, size))
            .is_some_and(|end| content <= *end)
        {
            return None;
        }
        let mut close = content;
        while close < text.len() {
            let end = self.line_end(close);
            // Pandoc wants the end of the line, which only a string in the
            // metadata can lack.
            if end == text.len() {
                break;
            }
            let line = text[close..end].trim_start_matches(' ');
            let run = line.chars().take_while(|ch| *ch == fence).count();
            if end - close - line.len() < self.options.tab_stop
                && run >= size
                && line[run..].trim_matches(scan::BLANK).is_empty()
            {
                return Some(CodeFence {
                    content,
                    close,
                    end: end + 1,
                    indent,
                    info,
                });
            }
            close = end + 1;
        }
        None
    }

    /// What stands after the marks of a fence, and where it ends: attributes
    /// can go on in the lines below.
    fn fence_info(&self, at: usize) -> Option<(FenceInfo, usize)> {
        let text = &self.source.text;
        let at = at + scan::spaces(&text[at..]);
        let ends_line = |end: usize| {
            text[end..self.line_end(end)]
                .trim_matches(scan::BLANK)
                .is_empty()
        };
        let info = &text[at..self.line_end(at)];
        // The name of a raw format stays in the line.
        if self.ext.raw_attribute
            && let Some((format, length)) = raw_attribute(info)
            && ends_line(at + length)
        {
            return Some((FenceInfo::Raw(format), at + length));
        }
        let word = info
            .find(|ch: char| scan::is_space(ch) || matches!(ch, '`' | '{' | '}'))
            .unwrap_or(info.len());
        let mut end = at + word;
        end += scan::spaces(&text[end..]);
        let mut attr = Attr::empty();
        if self.ext.fenced_code_attributes
            && let Some((parsed, length)) = attributes(&text[end..], self.ext.all_symbols_escapable)
        {
            attr = parsed;
            end += length;
        }
        if !ends_line(end) {
            return None;
        }
        if word > 0 {
            attr.classes.insert(0, language_class(&info[..word]));
        }
        Some((FenceInfo::Code(attr), end))
    }

    fn code_block(&mut self, out: &mut Vec<Block>) -> bool {
        let at = self.source.pos;
        let Some(fence) = self.code_fence(at) else {
            let marker = self.rest().trim_start_matches(' ');
            if let Some(ch) = marker.chars().next() {
                let size = marker.chars().take_while(|next| *next == ch).count();
                let end = self.source.text.len();
                let info = end - marker.len() + size;
                if size >= 3 && self.fence_info(info).is_some() {
                    self.source.unclosed_code.insert((ch, size), end);
                }
            }
            return false;
        };
        let text = self.text();
        let mut code = String::new();
        if fence.close > fence.content {
            for (index, line) in text[fence.content..fence.close - 1].split('\n').enumerate() {
                if index > 0 {
                    code.push('\n');
                }
                code.push_str(&line[scan::spaces(line).min(fence.indent)..]);
            }
        }
        self.source.pos = fence.end.min(text.len());
        out.push(match fence.info {
            FenceInfo::Code(attr) => Block::CodeBlock(attr, code),
            FenceInfo::Raw(format) => Block::RawBlock(format, code),
        });
        true
    }

    /// The text after the indentation of code or of a note at `at`: one tab, or
    /// as many spaces.
    fn after_indent(&self, at: usize) -> Option<usize> {
        let text = &self.source.text[at..];
        let tab = self.options.tab_stop;
        if tab > 0 && text.starts_with('\t') {
            return Some(at + 1);
        }
        (scan::spaces(text) >= tab).then_some(at + tab)
    }

    fn indented_code(&mut self, out: &mut Vec<Block>) -> bool {
        let text = self.text();
        let mut code = String::new();
        let mut at = self.source.pos;
        let mut end = at;
        while at < text.len() {
            let next = self.next_line(at);
            // Without an indentation, code is a line with an end, which only
            // the last one of a string in the metadata lacks.
            let is_code = self.options.tab_stop > 0 || text[..next].ends_with('\n');
            if self.blank_at(at) {
                // What is deeper than the indentation belongs to the code.
                let start = self.after_indent(at).unwrap_or(next);
                let line = text.get(start..next).unwrap_or_default();
                code.push_str(line.trim_end_matches('\n'));
                code.push('\n');
            } else if let Some(start) = self.after_indent(at).filter(|_| is_code) {
                code.push_str(&text[start..next]);
                end = next;
            } else {
                break;
            }
            at = next;
        }
        if end == self.source.pos {
            return false;
        }
        self.source.pos = end;
        out.push(Block::CodeBlock(
            Attr {
                classes: self.options.reading.indented_code_classes.clone(),
                ..Attr::empty()
            },
            code.trim_end_matches('\n').to_owned(),
        ));
        true
    }

    /// `\begin{code}` environments and `> ` bird tracks.
    fn literate_code(&mut self, out: &mut Vec<Block>) -> bool {
        let text = self.text();
        let start = self.source.pos;
        let mut code = String::new();
        let mut classes = vec!["haskell".to_owned(), "literate".to_owned()];
        if let Some(rest) = text[start..].strip_prefix("\\begin{code}\n") {
            let Some(length) = rest.find("\\end{code}") else {
                return false;
            };
            code.push_str(rest[..length].trim_end_matches('\n'));
            self.source.pos = start + "\\begin{code}\n".len() + length + "\\end{code}".len();
        } else {
            // An HTML tag can also start in the first column.
            let is_track = |at: usize, mark: char| {
                text[at..]
                    .strip_prefix(mark)
                    .is_some_and(|rest| mark == '>' || !rest.starts_with(char::is_alphabetic))
            };
            let Some(mark) = ['>', '<'].into_iter().find(|mark| is_track(start, *mark)) else {
                return false;
            };
            if mark == '<' {
                classes.pop();
            }
            let mut at = start;
            let mut lines = Vec::new();
            while is_track(at, mark) {
                let end = self.line_end(at);
                lines.push(&text[at + 1..end]);
                at = (end + 1).min(text.len());
            }
            let indented = lines
                .iter()
                .all(|line| line.is_empty() || line.starts_with(' '));
            let lines = lines.iter().map(|line| {
                if indented {
                    line.get(1..).unwrap_or("")
                } else {
                    line
                }
            });
            code = lines.collect::<Vec<_>>().join("\n");
            if !self.blank_at(at) {
                return false;
            }
            self.source.pos = at;
        }
        out.push(Block::CodeBlock(
            Attr {
                classes,
                ..Attr::empty()
            },
            code,
        ));
        true
    }

    // Quotes and line blocks

    pub(super) fn is_quote(&self, at: usize) -> bool {
        let text = &self.source.text[at..];
        let indent = scan::spaces(text);
        indent < self.options.tab_stop && text[indent..].starts_with('>')
    }

    /// Content of the quote starting at the current position, without marks.
    fn quoted_text(&mut self) -> String {
        let text = self.text();
        let mut quoted = String::new();
        let mut at = self.source.pos;
        loop {
            if self.is_quote(at) {
                at += scan::spaces(&text[at..]) + 1;
                at += usize::from(text[at..].starts_with(' '));
            }
            let end = self.line_end(at);
            quoted.push_str(&text[at..end]);
            quoted.push('\n');
            at = (end + 1).min(text.len());
            if at >= text.len()
                || !(self.is_quote(at)
                    || (end > 0 && !text[..end].ends_with('\n') && self.lazy(end)))
            {
                self.source.pos = at;
                return quoted;
            }
        }
    }

    /// Whether the line after the line feed at `at` lazily continues a quote.
    fn lazy(&self, at: usize) -> bool {
        self.line_continues(at) && !self.blank_at(at + 1)
    }

    fn block_quote(&mut self, out: &mut Vec<Block>) {
        let start = self.source.pos;
        let quoted = self.quoted_text();
        let lines = quoted.matches('\n').count() + 1;
        let origin = self.source.origin_from(start, lines);
        let blocks = self.nested_blocks(quoted, origin);
        out.push(Block::BlockQuote(blocks));
    }

    fn alert(&mut self, out: &mut Vec<Block>) -> bool {
        let line = &self.source.text[self.source.pos..self.line_end(self.source.pos)];
        let mark = line
            .trim_start_matches(scan::BLANK)
            .trim_start_matches('>')
            .trim_matches(scan::BLANK);
        let (class, title) = match mark.to_ascii_uppercase().as_str() {
            "[!NOTE]" => ("note", "Note"),
            "[!TIP]" => ("tip", "Tip"),
            "[!IMPORTANT]" => ("important", "Important"),
            "[!WARNING]" => ("warning", "Warning"),
            "[!CAUTION]" => ("caution", "Caution"),
            _ => return false,
        };
        let start = self.source.pos;
        let quoted = self.quoted_text();
        let lines = quoted.matches('\n').count();
        let origin = self.source.origin_from(self.next_line(start), lines);
        let body = quoted.split_once('\n').map_or("", |(_, body)| body);
        let div = |classes: &[&str], blocks| {
            Block::Div(
                Attr {
                    classes: classes.iter().map(|class| (*class).to_owned()).collect(),
                    ..Attr::empty()
                },
                blocks,
            )
        };
        let mut blocks = vec![div(
            &["title"],
            vec![Block::Para(vec![Inline::Str(title.into())])],
        )];
        blocks.extend(self.nested_blocks(body.to_owned(), origin));
        out.push(div(&[class, "alert"], blocks));
        true
    }

    fn line_block(&mut self, out: &mut Vec<Block>) -> bool {
        let text = self.text();
        let mut at = self.source.pos;
        let mut lines = Vec::new();
        while text[at..].starts_with('|') && self.is_ended(at) {
            let end = self.line_end(at);
            let body = &text[at + 1..end];
            if !body.is_empty() && !body.starts_with(' ') {
                break;
            }
            let body = body.strip_prefix(' ').unwrap_or(body);
            let indent = scan::spaces(body);
            let mut line = if body.trim_matches(scan::BLANK).is_empty() {
                String::new()
            } else {
                "\u{a0}".repeat(indent) + &body[indent..]
            };
            at = (end + 1).min(text.len());
            while text[at..].starts_with(' ') && !self.blank_at(at) && self.is_ended(at) {
                line.push(' ');
                line.push_str(text[at..self.line_end(at)].trim_start_matches(scan::BLANK));
                at = self.next_line(at);
            }
            lines.push(line);
        }
        if lines.is_empty() {
            return false;
        }
        let origin = self.source.origin_from(self.source.pos, 0);
        self.source.pos = at;
        let lines = lines
            .into_iter()
            .map(|line| {
                let inlines = self.nested(line, origin, |parser| parser.all_inlines());
                sequence::trim(inlines)
            })
            .collect();
        out.push(Block::LineBlock(lines));
        true
    }

    /// At least three `*`, `-` or `_`, optionally spaced.
    pub(super) fn is_rule(&self, at: usize) -> bool {
        let line = &self.source.text[at..self.line_end(at)];
        let mut marks = line.chars().filter(|ch| *ch != ' ');
        let Some(mark @ ('*' | '-' | '_')) = marks.next() else {
            return false;
        };
        let mut count = 1;
        for ch in marks {
            if ch != mark {
                return false;
            }
            count += 1;
        }
        count >= 3
    }

    // Headings

    fn heading(&mut self, out: &mut Vec<Block>) -> bool {
        self.setext_heading(out)
            || (self.rest().starts_with(self.atx_mark())
                && self.is_ended(self.source.pos)
                && self.atx_heading(out))
    }

    /// In literate Haskell a `#` in the first column belongs to the compiler.
    fn atx_mark(&self) -> char {
        if self.ext.literate_haskell { '=' } else { '#' }
    }

    /// The number of marks that start a heading at `at`, unless something after
    /// them says that it is none.
    fn atx_level(&self, at: usize) -> Option<usize> {
        let marks = self.source.text[at..].chars();
        let level = marks.take_while(|ch| *ch == self.atx_mark()).count();
        let next = self.source.text[at + level..].chars().next();
        let is_text = (self.ext.fancy_lists && matches!(next, Some('.' | ')')))
            || (self.ext.space_in_atx_header && next.is_some_and(|ch| !scan::BLANK.contains(&ch)));
        (!is_text).then_some(level)
    }

    fn atx_heading(&mut self, out: &mut Vec<Block>) -> bool {
        let start = self.source.pos;
        let Some(level) = self.atx_level(start) else {
            return false;
        };
        let Some((mut attr, inlines, raw, end)) = self.heading_text(start + level, true) else {
            return false;
        };
        self.source.pos = self.skip_blank_lines(self.next_line(end));
        self.finish_heading(level as i64, &mut attr, inlines, &raw, out);
        true
    }

    /// Attributes, content and raw content of the heading text at `at`, and
    /// where its attributes end. It ends at the first line feed that is not
    /// inside code, math, a tag, raw TeX or its attributes.
    fn heading_text(&mut self, at: usize, atx: bool) -> Option<(Attr, Vec<Inline>, String, usize)> {
        let saved = self.checkpoint();
        let start = at + scan::spaces(&self.source.text[at..]);
        self.source.pos = start;
        // What does not close in a heading can close in a paragraph.
        let failed = std::mem::take(&mut self.source.failed);
        self.in_heading = true;
        let mut inlines = Vec::new();
        let mut closing = self.heading_end(atx);
        while closing.is_none() && self.inline(&mut inlines) {
            closing = self.heading_end(atx);
        }
        self.in_heading = false;
        self.source.failed = failed;
        let Some((attr, end)) = closing else {
            self.restore(saved);
            return None;
        };
        let raw = self.source.text[start..self.source.pos].to_owned();
        Some((attr, inlines, raw, end))
    }

    /// Closing marks and attributes that end a heading at the current position,
    /// and where they end.
    fn heading_end(&mut self, atx: bool) -> Option<(Attr, usize)> {
        let text = self.text();
        let line_end = self.line_end(self.source.pos);
        let mut at = self.source.pos;
        let mut attr = Attr::empty();
        if self.ext.mmd_header_identifiers
            && text[at..].starts_with('[')
            && !(self.ext.footnotes && text[at..].starts_with("[^"))
            && let Some(close) = self.matching_bracket(at).filter(|close| *close < line_end)
        {
            let after = &text[close + 1..line_end];
            if after
                .trim_matches(' ')
                .trim_matches(self.atx_mark())
                .trim_matches(scan::BLANK)
                .is_empty()
            {
                attr.identifier = text[at + 1..close]
                    .split_whitespace()
                    .collect::<String>()
                    .to_lowercase();
                at = close + 1;
                at += scan::spaces(&text[at..]);
            }
        }
        if atx {
            let marks = text[at..].chars().take_while(|ch| *ch == self.atx_mark());
            at += marks.count();
        }
        at += scan::spaces(&text[at..]);
        if self.ext.header_attributes
            && text[at..].starts_with('{')
            && let Some((parsed, length)) = attributes(&text[at..], self.ext.all_symbols_escapable)
        {
            attr = parsed;
            at += length;
        }
        text[at..self.line_end(at)]
            .trim_matches(scan::BLANK)
            .is_empty()
            .then_some((attr, at))
    }

    /// The level and the start of the underline below the line at `at`.
    fn setext_underline(&self, at: usize) -> Option<(i64, usize)> {
        let text = &self.source.text;
        let underline = self.next_line(at);
        let mark = text[underline..].chars().next();
        let level = match mark {
            Some('=') => 1,
            Some('-') => 2,
            _ => return None,
        };
        text[underline..self.line_end(underline)]
            .trim_end_matches(scan::BLANK)
            .chars()
            .all(|ch| Some(ch) == mark && self.is_ended(underline))
            .then_some((level, underline))
    }

    fn setext_heading(&mut self, out: &mut Vec<Block>) -> bool {
        let start = self.source.pos;
        let text = self.text();
        let content = start + scan::spaces(&text[start..]);
        let Some((level, underline)) = self.setext_underline(start) else {
            return false;
        };
        let saved = self.checkpoint();
        let Some((mut attr, inlines, raw, end)) = self.heading_text(content, false) else {
            return false;
        };
        // Code or raw TeX can hold the line that looks like an underline.
        if inlines.is_empty() || self.line_end(end) != self.line_end(start) {
            self.restore(saved);
            return false;
        }
        self.source.pos = self.next_line(underline);
        self.finish_heading(level, &mut attr, inlines, &raw, out);
        true
    }

    fn finish_heading(
        &mut self,
        level: i64,
        attr: &mut Attr,
        inlines: Vec<Inline>,
        raw: &str,
        out: &mut Vec<Block>,
    ) {
        let inlines = sequence::trim(inlines);
        self.register_heading(attr, &inlines, raw);
        out.push(Block::Header(level, attr.clone(), inlines));
    }

    // Divs, HTML and TeX

    /// End of a closing `:::` fence line at `at`.
    pub(super) fn div_fence_end(&self, at: usize) -> Option<usize> {
        let line = &self.source.text[at..self.line_end(at)];
        (self.is_ended(at)
            && line.starts_with(":::")
            && line
                .trim_start_matches(':')
                .trim_matches(scan::BLANK)
                .is_empty())
        .then(|| self.next_line(at))
    }

    fn fenced_div(&mut self, out: &mut Vec<Block>) -> bool {
        let start = self.source.pos;
        let line_end = self.line_end(start);
        let line = &self.source.text[start..line_end];
        let body = line.trim_start_matches(':');
        if line.len() - body.len() < 3 {
            return false;
        }
        let body = body.trim_start_matches(scan::BLANK);
        let body_start = line_end - body.len();
        // The attributes can go on in the lines below.
        let braced = attributes(
            &self.source.text[body_start..],
            self.ext.all_symbols_escapable,
        );
        let (attr, end) = if let Some((attr, length)) = braced {
            (attr, body_start + length)
        } else {
            // Braces that hold no attributes are a word like any other.
            let word = body.find(scan::is_space).unwrap_or(body.len());
            if word == 0 {
                return false;
            }
            let mut attr = Attr::empty();
            attr.classes.push(body[..word].to_owned());
            (attr, body_start + word)
        };
        let line_end = self.line_end(end);
        let rest = &self.source.text[end..line_end];
        if !rest.trim_matches(scan::BLANK).trim_matches(':').is_empty() {
            return false;
        }
        self.source.pos = (line_end + 1).min(self.source.text.len());
        self.div_level += 1;
        let blocks = self.deeper(|parser| {
            parser.blocks_until(|parser| parser.div_fence_end(parser.source.pos).is_some())
        });
        self.div_level -= 1;
        if let Some(end) = self.div_fence_end(self.source.pos) {
            self.source.pos = end;
        } else {
            self.warn_unclosed_div(start);
        }
        out.push(Block::Div(attr, blocks));
        true
    }

    fn warn_unclosed_div(&mut self, start: usize) {
        let message = format!(
            "Div at {} unclosed at {}, closing implicitly.",
            self.place(start),
            self.place(self.source.pos)
        );
        self.warn(start, message);
    }

    fn native_div(&mut self, out: &mut Vec<Block>) -> bool {
        if !self.ext.native_divs {
            return false;
        }
        let start = self.source.pos;
        let Some(tag) = self
            .source
            .html_tag(self.source.pos)
            .filter(|tag| tag.is_open("div"))
        else {
            return false;
        };
        self.source.pos += tag.length;
        let outer = self.html_block.replace("div".into());
        let blocks = self.deeper(|parser| {
            parser.source.pos += scan::spaces(parser.rest());
            parser.blocks_until(|parser| parser.closes_html_block(parser.source.pos))
        });
        if self.closes_html_block(self.source.pos)
            && let Some(close) = self.source.html_tag(self.source.pos)
        {
            self.source.pos += close.length;
        } else {
            self.warn_unclosed_div(start);
        }
        self.html_block = outer;
        out.push(Block::Div(html_attr(tag), blocks));
        true
    }

    fn html_block(&mut self, out: &mut Vec<Block>) -> bool {
        if !self.ext.raw_html {
            return false;
        }
        let start = self.source.pos;
        let Some(tag) = self.source.html_tag(start) else {
            return self.loose_html_block(out);
        };
        if !tag.is_block() {
            return false;
        }
        if tag.kind == TagKind::Comment && self.options.reading.strip_comments {
            self.source.pos += tag.length;
            self.source.pos += scan::spaces(self.rest());
            return true;
        }
        if tag.kind == TagKind::Open {
            let verbatim = matches!(tag.name.as_str(), "pre" | "script" | "style" | "textarea");
            let closes = self.source.closes_element(&tag.name, start);
            if verbatim
                && closes
                && let Some(end) = self.source.element_end(start, &tag)
            {
                self.raw_html(end, out);
                return true;
            }
            if self.ext.markdown_attribute {
                let active = match tag.attribute("markdown") {
                    Some("0") => false,
                    Some(_) => true,
                    None => self.markdown_attribute,
                };
                if active {
                    let outer = std::mem::replace(&mut self.markdown_attribute, true);
                    self.html_container(tag, out);
                    self.markdown_attribute = outer;
                    return true;
                }
            } else if self.ext.markdown_in_html_blocks {
                self.html_container(tag, out);
                return true;
            }
            if !tag.is_inline()
                && closes
                && let Some(end) = self.source.element_end(start, &tag)
            {
                self.raw_html_block(end, out);
                return true;
            }
        }
        self.raw_html_block(start + tag.length, out);
        true
    }

    /// An element whose tag has attributes that are not valid: it stays as it is.
    fn loose_html_block(&mut self, out: &mut Vec<Block>) -> bool {
        let start = self.source.pos;
        let Some(tag) = scan::loose_block_tag(self.rest()) else {
            return false;
        };
        let end = if tag.self_closing {
            Some(start + tag.length)
        } else if self.source.closes_element(&tag.name, start) {
            self.source.element_end(start, &tag)
        } else {
            None
        };
        if let Some(end) = end {
            self.raw_html_block(end, out);
        }
        end.is_some()
    }

    fn raw_html_block(&mut self, end: usize, out: &mut Vec<Block>) {
        self.raw_html(end, out);
        self.source.pos += scan::spaces(self.rest());
    }

    /// Raw HTML up to `end`. The blanks after it stay, and indent what follows.
    fn raw_html(&mut self, end: usize, out: &mut Vec<Block>) {
        let raw = self.source.text[self.source.pos..end].to_owned();
        out.push(Block::RawBlock("html".into(), raw));
        self.source.pos = end;
    }

    /// An element whose content is Markdown: raw tags around parsed blocks.
    fn html_container(&mut self, tag: Tag, out: &mut Vec<Block>) {
        let start = self.source.pos;
        let opening = out.len();
        let raw = self.source.text[start..start + tag.length].to_owned();
        out.push(Block::RawBlock("html".into(), raw));
        self.source.pos += tag.length;
        self.source.pos += scan::spaces(self.rest());
        if tag.self_closing || is_void(&tag.name) {
            return;
        }
        let indent = if self.rest().starts_with('\n') {
            self.source.pos += 1;
            let indent = scan::spaces(self.rest());
            if self.blank_at(self.source.pos) {
                0
            } else {
                indent
            }
        } else {
            0
        };
        let outer = self.html_block.replace(tag.name.clone());
        let blocks = self.deeper(|parser| {
            let mut blocks = Vec::new();
            loop {
                let at = parser.skip_blank_lines(parser.source.pos);
                parser.source.pos = at + scan::spaces(&parser.source.text[at..]).min(indent);
                if parser.at_end()
                    || parser.error.is_some()
                    || parser.closes_html_block(parser.source.pos)
                    || (parser.div_level > 0 && parser.div_fence_end(parser.source.pos).is_some())
                {
                    return blocks;
                }
                let before = parser.source.pos;
                parser.block(&mut blocks);
                if parser.source.pos == before {
                    parser.literal_character(&mut blocks);
                }
            }
        });
        out.extend(blocks);
        if self.closes_html_block(self.source.pos)
            && let Some(close) = self.source.html_tag(self.source.pos)
        {
            out[opening] = Block::RawBlock("html".into(), tag.render_without("markdown"));
            self.raw_html(self.source.pos + close.length, out);
        }
        self.html_block = outer;
    }

    fn tex_block(&mut self, out: &mut Vec<Block>) -> bool {
        let start = self.source.pos + scan::spaces(self.rest());
        // Indented TeX is a block only if it cannot be part of a paragraph.
        if start > self.source.pos && self.inline_tex(start).is_some() {
            return false;
        }
        let Some(end) = self.source.tex_blocks(start) else {
            return false;
        };
        let raw = self.source.text[start..end].to_owned();
        self.source.pos = tex::after_block(&self.source.text, end);
        let raw = if self.ext.latex_macros {
            self.expand_code(&raw, start)
        } else {
            self.unexpanded_code(&raw, start)
        };
        let raw = raw.trim_matches(scan::BLANK).to_owned();
        out.push(Block::RawBlock("tex".into(), raw));
        true
    }

    // Definitions

    fn footnote_definition(&mut self) -> bool {
        let text = self.text();
        let first_line = self.source.pos;
        let start = first_line + scan::spaces(self.rest());
        let Some((label, length)) = note_label(&text[start..]) else {
            return false;
        };
        let mut at = start + length;
        if !text[at..].starts_with(':') {
            return false;
        }
        let label = label.to_owned();
        at += 1;
        // The spaces before the text indent it, as on the lines that follow.
        if self.blank_at(at) {
            at += scan::spaces(&text[at..]);
            if !self.blank_at(self.next_line(at)) {
                at = self.next_line(at);
            }
        }
        let mut raw = String::new();
        let mut first = true;
        loop {
            // A run of nonblank lines; indentation is optional after the first.
            while at < text.len() && !self.blank_at(at) {
                if !first
                    && note_label(&text[at..]).is_some_and(|(_, n)| text[at + n..].starts_with(':'))
                {
                    break;
                }
                if self.closes_fenced_div(at) {
                    break;
                }
                let end = self.line_end(at);
                raw.push_str(&text[self.after_indent(at).unwrap_or(at)..end]);
                raw.push('\n');
                at = (end + 1).min(text.len());
                first = false;
            }
            let next = self.skip_blank_lines(at);
            if next == at || next >= text.len() || self.after_indent(next).is_none() {
                break;
            }
            for _ in 0..text[at..next].matches('\n').count() {
                raw.push('\n');
            }
            at = next;
        }
        self.source.pos = at;
        let source_length = raw.len();
        let outer = std::mem::replace(&mut self.in_note, true);
        let list = std::mem::replace(&mut self.in_list_item, false);
        let number = self.note_number;
        let lines = raw.matches('\n').count() + 2;
        let origin = self.source.origin_from(first_line, lines);
        let blocks = self.nested_blocks(raw, origin);
        self.note_number = number;
        self.in_note = outer;
        self.in_list_item = list;
        let line = self.line_number(start);
        let place = self.place(first_line);
        let note = Footnote {
            label: label.clone(),
            blocks,
            source_length,
            line,
            place: place.clone(),
        };
        if self.defined.footnotes.insert(label.clone(), note).is_some() {
            self.incomplete = true;
            let message = format!("Duplicate note reference '{label}' at {place}");
            self.warn_late(first_line, message);
        }
        true
    }

    /// `[label]: url "title" {attributes}`.
    fn link_definition(&mut self) -> bool {
        let text = self.text();
        let start = self.source.pos + scan::spaces(self.rest());
        let Some(close) = self.matching_bracket(start) else {
            return false;
        };
        if !text[close + 1..].starts_with(':') {
            return false;
        }
        let label = text[start + 1..close].to_owned();
        let mut at = self.skip_spaces_newline(close + 2);
        if text[at..].starts_with('[') {
            return false;
        }
        let mut url = String::new();
        if text[at..].starts_with('<')
            && let Some((target, end)) = self.angle_target(at)
        {
            url = target;
            at = end;
        } else {
            loop {
                let gap = scan::spaces(&text[at..]);
                if text[at + gap..].starts_with('\n')
                    || text[at..].is_empty()
                    || self.definition_tail(at).is_some()
                {
                    break;
                }
                if gap > 0 {
                    url.push(' ');
                    at += gap;
                    if text[at..].starts_with('[') {
                        return false;
                    }
                }
                // A space that is neither blank nor part of a URL ends the
                // attempt: this is not a definition.
                if text[at..].starts_with(scan::is_space) {
                    return false;
                }
                while let Some(ch) = text[at..].chars().next().filter(|ch| !scan::is_space(*ch)) {
                    let (decoded, length) = self.literal_char(at, ch);
                    url.push_str(&decoded);
                    at += length;
                }
            }
        }
        let mut title = String::new();
        if let Some((parsed, end)) = self.definition_title(at) {
            title = parsed;
            at = end;
        }
        let mut attr = Attr::empty();
        if self.ext.link_attributes {
            let next = self.skip_spaces_newline(at);
            if let Some((parsed, length)) =
                attributes(&text[next..], self.ext.all_symbols_escapable)
            {
                attr = parsed;
                at = next + length;
            }
        }
        if self.ext.mmd_link_attributes {
            loop {
                let next = self.skip_spaces_newline(at);
                let Some((key, value, length)) =
                    super::attributes::key_value(&text[next..], self.ext.all_symbols_escapable)
                        .filter(|_| next > at)
                else {
                    break;
                };
                add_key_value(&mut attr, key, value);
                at = next + length;
            }
        }
        if !self.blank_at(at) {
            return false;
        }
        let line = self.line_number(start);
        let first_line = self.source.pos;
        self.source.pos = self.next_line(at);
        let key = scan::normalize_label(&label);
        let link = LinkTarget {
            attr,
            target: Target {
                url: self.rebased(scan::escape_uri(url.trim_matches(scan::BLANK))),
                title,
            },
            label: label.clone(),
            line,
        };
        if let Some(previous) = self.defined.links.insert(key, link.clone()) {
            self.incomplete = true;
            if previous.target != link.target || previous.attr != link.attr {
                let place = self.place(first_line);
                let message = format!("Duplicate link reference '[{label}]' at {place}");
                self.warn_late(first_line, message);
            }
        }
        true
    }

    /// Whether a title or attributes start after the blanks at `at`.
    fn definition_tail(&self, at: usize) -> Option<()> {
        let next = self.skip_spaces_newline(at);
        let rest = &self.source.text[next..];
        (self.definition_title(at).is_some()
            || (self.ext.link_attributes
                && attributes(rest, self.ext.all_symbols_escapable).is_some())
            || (self.ext.mmd_link_attributes
                && next > at
                && super::attributes::key_value(rest, self.ext.all_symbols_escapable).is_some()))
        .then_some(())
    }

    fn definition_title(&self, at: usize) -> Option<(String, usize)> {
        let next = self.skip_spaces_newline(at);
        if next == at {
            return None;
        }
        let rest = &self.source.text[next..];
        if rest.starts_with('(') {
            let line = &rest[..rest.find("\n\n").unwrap_or(rest.len())];
            let mut depth = 0usize;
            for (index, ch) in line.char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            return self
                                .blank_or_attributes(next + index + 1)
                                .then(|| (rest[1..index].to_owned(), next + index + 1));
                        }
                    }
                    _ => {}
                }
            }
            return None;
        }
        self.quoted_title(next, 0)
    }

    fn blank_or_attributes(&self, at: usize) -> bool {
        self.blank_at(at)
            || self.source.text[at..]
                .trim_start_matches(' ')
                .starts_with('{')
    }

    /// `*[ABBR]: expansion` lines are recognized and dropped.
    fn abbreviation(&mut self) -> bool {
        let line = &self.source.text[self.source.pos..self.line_end(self.source.pos)];
        let Some(rest) = line.strip_prefix("*[") else {
            return false;
        };
        if !rest.contains("]:") {
            return false;
        }
        self.source.pos = self.next_line(self.source.pos);
        true
    }
}

/// `[^label]` at the start of `text`: the label and the marker's length.
pub(super) fn note_label(text: &str) -> Option<(&str, usize)> {
    let rest = text.strip_prefix("[^")?;
    let length = rest.find(|ch: char| scan::is_space(ch) || matches!(ch, '^' | '[' | ']'))?;
    (length > 0 && rest[length..].starts_with(']')).then(|| (&rest[..length], length + 3))
}

/// Class for a bare language name, normalizing two common spellings.
fn language_class(name: &str) -> String {
    let lower = name.to_lowercase();
    match lower.as_str() {
        "c++" => "cpp".into(),
        "objective-c" => "objectivec".into(),
        _ => lower,
    }
}

fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

pub(super) fn html_attr(tag: Tag) -> Attr {
    let mut attr = Attr::empty();
    for (key, value) in tag.attributes {
        add_key_value(&mut attr, key, value);
    }
    attr
}
