//! Block grammar: Pandoc's `block` alternatives in the reference order.
use super::inlines::{self, Builder};
use super::{HeaderStyle, Note, Parser, Target, stringify, to_key};
use folio_core::model::{
    Attr, Block, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
};

/// One alternative of Pandoc's `block` choice.
type BlockParser<'s, 'c> = fn(&mut Parser<'s, 'c>) -> Option<Vec<Block>>;

/// Characters usable for section adornments and transitions.
pub(super) const UNDERLINE_CHARS: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

impl<'s, 'c> Parser<'s, 'c> {
    pub(in crate::rst) fn parse_document(&mut self) -> Vec<Block> {
        self.blank_lines();
        self.parse_blocks()
    }

    pub(in crate::rst) fn parse_blocks(&mut self) -> Vec<Block> {
        let mut out = Vec::new();
        while !self.at_eof() {
            let before = self.pos;
            match self.block() {
                Some(blocks) => out.extend(blocks),
                None => self.pos += 1,
            }
            if self.pos == before {
                self.pos += 1;
            }
        }
        out
    }

    /// Pandoc's `block`.
    pub(super) fn block(&mut self) -> Option<Vec<Block>> {
        if self.at_eof() {
            return None;
        }
        let alternatives: [BlockParser<'s, 'c>; 17] = [
            Self::code_block,
            Self::literate_code,
            Self::block_quote,
            Self::field_list,
            Self::definition,
            Self::directive,
            Self::anchor,
            Self::comment,
            Self::header,
            Self::hrule,
            Self::line_block,
            Self::table,
            Self::option_list,
            Self::bullet_list,
            Self::ordered_list,
            Self::definition_list,
            Self::para,
        ];
        for alternative in alternatives {
            let start = self.pos;
            let last = self.last_str_end;
            if let Some(blocks) = alternative(self) {
                return Some(blocks);
            }
            self.pos = start;
            self.last_str_end = last;
        }
        self.blank_lines().map(|_| Vec::new())
    }

    /// Haskell between `\\begin{code}` and `\\end{code}` or after `>` marks.
    fn literate_code(&mut self) -> Option<Vec<Block>> {
        if !self.st.literate {
            return None;
        }
        let mut lines = Vec::new();
        if self.peek() == Some('>') {
            while self.peek() == Some('>') {
                self.pos += 1;
                lines.push(self.any_line()?);
            }
            let indented = |line: &String| line.is_empty() || line.starts_with(' ');
            if lines.iter().all(indented) {
                for line in &mut lines {
                    line.drain(..line.len().min(1));
                }
            }
            if !self.at_eof() {
                self.blank_lines()?;
            }
        } else {
            if self.any_line()?.trim_end() != "\\begin{code}" {
                return None;
            }
            loop {
                let line = self.any_line()?;
                if line.trim_end() == "\\end{code}" {
                    break;
                }
                lines.push(line);
            }
            if !self.at_eof() {
                self.blank_lines()?;
            }
        }
        let attr = Attr {
            classes: vec!["haskell".to_owned(), "literate".to_owned()],
            ..Attr::empty()
        };
        let code = lines.join("\n").trim_end_matches('\n').to_owned();
        Some(vec![Block::CodeBlock(attr, code)])
    }

    /// Pandoc's `indentedBlock`: indented lines, possibly separated by blank
    /// lines, with up to the first line's indentation removed.
    pub(super) fn indented_block(&mut self) -> Option<String> {
        self.gobbled_block(self.count_spaces(self.pos))
    }

    /// The smallest indentation of the indented lines from here on.
    fn least_indentation(&self) -> usize {
        let mut least = self.count_spaces(self.pos);
        let mut start = self.pos;
        while start < self.c.len() {
            let end = self.c[start..]
                .iter()
                .position(|ch| *ch == '\n')
                .map_or(self.c.len(), |length| start + length);
            if !self.c[start..end].iter().all(|ch| ch.is_whitespace()) {
                let indent = self.count_spaces(start);
                if indent == 0 {
                    break;
                }
                least = least.min(indent);
            }
            start = end + 1;
        }
        least
    }

    fn gobbled_block(&mut self, indent: usize) -> Option<String> {
        let start = self.pos;
        if indent == 0 {
            return None;
        }
        let mut lines = Vec::new();
        loop {
            let save = self.pos;
            let blanks = self.blank_lines().unwrap_or_default();
            if !matches!(self.peek(), Some(' ' | '\t')) {
                self.pos = save;
                break;
            }
            let mut gobbled = 0;
            while gobbled < indent && self.peek() == Some(' ') {
                self.pos += 1;
                gobbled += 1;
            }
            let line = self.any_line().unwrap_or_default();
            lines.push(blanks + &line);
        }
        if lines.is_empty() {
            self.pos = start;
            return None;
        }
        self.blank_lines();
        let mut out = lines.join("\n");
        out.push('\n');
        Some(out)
    }

    pub(super) fn count_spaces(&self, index: usize) -> usize {
        let mut end = index;
        while matches!(self.c.get(end), Some(' ' | '\t')) {
            end += 1;
        }
        end - index
    }

    /// Inlines up to (not including) the end of the current line.
    pub(super) fn line_inlines(&mut self) -> Option<Builder> {
        let mut out = Builder::default();
        let mut any = false;
        while !self.at_eof() && self.peek() != Some('\n') {
            match self.inline() {
                Some(piece) => {
                    any = true;
                    out.extend(piece)
                }
                None => break,
            }
        }
        any.then_some(out)
    }

    /// `::` on its own line followed by a literal block.
    fn code_block(&mut self) -> Option<Vec<Block>> {
        if !self.eat_str("::") || !self.blank_line_at(self.pos) {
            return None;
        }
        self.pos = self.line_end(self.pos) + 1;
        if !self.blank_line_at(self.pos) {
            return None;
        }
        self.pos = self.line_end(self.pos) + 1;
        self.code_block_body().map(|block| vec![block])
    }

    /// Pandoc's `codeBlockBody`: an indented or quoted literal block.
    fn code_block_body(&mut self) -> Option<Block> {
        let raw = self.indented_block().or_else(|| self.quoted_block())?;
        Some(Block::CodeBlock(
            Attr::empty(),
            strip_trailing_newlines(&raw),
        ))
    }

    fn quoted_block(&mut self) -> Option<String> {
        let quote = self.peek().filter(|ch| UNDERLINE_CHARS.contains(*ch))?;
        let mut lines = Vec::new();
        while self.peek() == Some(quote) {
            lines.push(self.any_line().unwrap_or_default());
        }
        self.blank_lines();
        let mut out = lines.join("\n");
        out.push('\n');
        Some(out)
    }

    fn block_quote(&mut self) -> Option<Vec<Block>> {
        // Text above less indented text is a quotation inside this one.
        let raw = self.gobbled_block(self.least_indentation())?;
        let contents = self.parse_blocks_text(&(raw + "\n\n"), false);
        Some(vec![Block::BlockQuote(contents)])
    }

    /// Pandoc's `rawFieldListItem`: name and raw body.
    pub(super) fn raw_field_item(&mut self, min_indent: usize) -> Option<(String, String)> {
        let start = self.pos;
        let indent = self.count_spaces(self.pos);
        if indent < min_indent || self.c[self.pos..self.pos + indent].contains(&'\t') {
            return None;
        }
        self.pos += indent;
        if !self.eat(':') {
            self.pos = start;
            return None;
        }
        let name_start = self.pos;
        if matches!(self.peek(), None | Some('\n')) {
            self.pos = start;
            return None;
        }
        self.pos += 1;
        while self.peek().is_some_and(|ch| ch != ':' && ch != '\n') {
            self.pos += 1;
        }
        if !self.eat(':') {
            self.pos = start;
            return None;
        }
        let name: String = self.c[name_start..self.pos - 1].iter().collect();
        if self.peek() != Some('\n') && self.skip_spaces() == 0 {
            self.pos = start;
            return None;
        }
        let first = self.any_line().unwrap_or_default();
        let mut rest = String::new();
        if self.count_spaces(self.pos) > indent && !self.blank_line_at(self.pos) {
            rest = self.indented_block().unwrap_or_default();
        }
        let mut raw = if first.is_empty() {
            String::new()
        } else {
            first + "\n"
        };
        raw.push_str(&rest);
        Some((name, raw))
    }

    fn field_list(&mut self) -> Option<Vec<Block>> {
        let indent = self.count_spaces(self.pos);
        let mut items = Vec::new();
        while let Some((name, raw)) = self.raw_field_item(indent) {
            let term = self.parse_inline_text(&name);
            let mut contents = self.parse_blocks_text(&(raw + "\n"), false);
            let paras = contents
                .iter()
                .filter(|block| matches!(block, Block::Para(_)))
                .count();
            if paras == 1
                && let Some(Block::Para(inlines)) = contents.last_mut()
            {
                let inlines = std::mem::take(inlines);
                *contents.last_mut().unwrap() = Block::Plain(inlines);
            }
            self.blank_lines();
            items.push((term, vec![contents]));
        }
        (!items.is_empty()).then(|| vec![Block::DefinitionList(items)])
    }

    /// Hyperlink targets, anonymous targets, footnotes, citations and
    /// substitution definitions: registered, producing no blocks.
    fn definition(&mut self) -> Option<Vec<Block>> {
        if self.starts_with("__ ") {
            self.pos += 2;
            let target = self.target_uri()?;
            self.st.anonymous_keys.push(target);
            return Some(Vec::new());
        }
        if !self.starts_with("..") {
            return None;
        }
        let start = self.pos;
        if self.eat_str(".. __:") {
            let target = self.target_uri()?;
            self.st.anonymous_keys.push(target);
            return Some(Vec::new());
        }
        self.pos = start;
        if let Some(blocks) = self.substitution_definition() {
            return Some(blocks);
        }
        self.pos = start;
        if let Some(blocks) = self.regular_key() {
            return Some(blocks);
        }
        self.pos = start;
        self.note_block()
    }

    fn regular_key(&mut self) -> Option<Vec<Block>> {
        if !self.eat_str(".. _") {
            return None;
        }
        let name = self.target_name()?;
        let target = self.target_uri()?;
        self.st.keys.insert(to_key(&name), target);
        Some(Vec::new())
    }

    /// A target name up to its colon: `` `quoted` `` or any text.
    fn target_name(&mut self) -> Option<String> {
        if self.peek() == Some('`') {
            let start = self.pos + 1;
            let mut end = start;
            while self.c.get(end).is_some_and(|ch| *ch != '`' && *ch != '\n') {
                end += 1;
            }
            if self.c.get(end) == Some(&'`') && self.c.get(end + 1) == Some(&':') {
                self.pos = end + 2;
                return Some(self.c[start..end].iter().collect());
            }
            return None;
        }
        let start = self.pos;
        while self.peek().is_some_and(|ch| ch != ':' && ch != '\n') {
            self.pos += 1;
        }
        if self.pos == start || !self.eat(':') {
            return None;
        }
        Some(self.c[start..self.pos - 1].iter().collect())
    }

    /// Pandoc's `targetURI`: continuation lines join without whitespace.
    fn target_uri(&mut self) -> Option<Target> {
        self.skip_spaces();
        if self.peek() == Some('\n')
            && self.count_spaces(self.pos + 1) > 0
            && !self.blank_line_at(self.pos + 1)
        {
            self.pos += 1;
        }
        let mut contents = String::new();
        loop {
            match self.peek() {
                Some('\n') => {
                    let spaces = self.count_spaces(self.pos + 1);
                    let next = self.c.get(self.pos + 1 + spaces).copied();
                    if spaces > 0 && next.is_some_and(|ch| ch != '\n') {
                        self.pos += 1 + spaces;
                    } else {
                        break;
                    }
                }
                Some(ch) => {
                    contents.push(ch);
                    self.pos += 1;
                }
                None => break,
            }
        }
        let contents = contents.trim_matches(super::is_space).to_owned();
        if contents.is_empty() {
            return None;
        }
        self.eat('\n');
        self.blank_lines();
        let url = match contents
            .strip_prefix('`')
            .and_then(|inner| inner.strip_suffix("`_"))
        {
            Some(name) => format!("{name}_"),
            None if contents.ends_with('_') => contents,
            None => inlines::escape_uri(&contents),
        };
        Some(Target {
            url,
            ..Target::default()
        })
    }

    /// `.. [label] body` footnotes and citations.
    fn note_block(&mut self) -> Option<Vec<Block>> {
        if !self.eat_str("..") || self.skip_spaces() == 0 {
            return None;
        }
        let (label, citation) = match self.note_marker() {
            Some(label) => (label, false),
            None => {
                let start = self.pos;
                if !self.eat('[') {
                    return None;
                }
                match self.simple_reference_name() {
                    Some(name) if self.eat(']') => (name, true),
                    _ => {
                        self.pos = start;
                        return None;
                    }
                }
            }
        };
        let first = if self.peek() == Some('\n') {
            self.pos += 1;
            String::new()
        } else if self.skip_spaces() > 0 {
            self.any_line().unwrap_or_default()
        } else {
            return None;
        };
        let blanks = self.blank_lines().unwrap_or_default();
        let rest = self.indented_block().unwrap_or_default();
        let raw = format!("{first}\n{blanks}{rest}\n");
        let outer = std::mem::take(&mut self.st.sources.warnings);
        let body = self.parse_blocks_text(&raw, false);
        let warnings = std::mem::replace(&mut self.st.sources.warnings, outer);
        if citation {
            self.st.keys.insert(
                to_key(&label),
                Target {
                    url: format!("#{label}"),
                    title: String::new(),
                    attr: Attr {
                        classes: vec!["citation".to_owned()],
                        ..Attr::empty()
                    },
                },
            );
            self.st.sources.warnings.extend(warnings);
            self.st.citations.insert(label, body);
        } else {
            self.st.notes.push(Note {
                label,
                body,
                warnings,
            });
        }
        Some(Vec::new())
    }

    /// `.. _name:` targets that label the following block.
    fn anchor(&mut self) -> Option<Vec<Block>> {
        let mut names = Vec::new();
        loop {
            let save = self.pos;
            if !self.eat_str(".. _") {
                break;
            }
            let Some(name) = self.target_name() else {
                self.pos = save;
                break;
            };
            self.skip_spaces();
            if !self.eat('\n') {
                self.pos = save;
                break;
            }
            self.blank_lines();
            names.push(name);
        }
        if names.is_empty() {
            return None;
        }
        for name in &names {
            self.st.keys.insert(
                to_key(name),
                Target {
                    url: format!("#{name}"),
                    ..Target::default()
                },
            );
        }
        let blocks = self.block()?;
        if let [Block::Header(level, attr, text)] = blocks.as_slice() {
            let mut names = names;
            let identifier = names.pop().unwrap_or_default();
            let mut text = text.clone();
            text.extend(names.into_iter().rev().map(|name| {
                Inline::Span(
                    Attr {
                        identifier: name,
                        ..Attr::empty()
                    },
                    Vec::new(),
                )
            }));
            return Some(vec![Block::Header(
                *level,
                Attr {
                    identifier,
                    ..attr.clone()
                },
                text,
            )]);
        }
        Some(names.into_iter().rev().fold(blocks, |inner, name| {
            vec![Block::Div(
                Attr {
                    identifier: name,
                    ..Attr::empty()
                },
                inner,
            )]
        }))
    }

    fn comment(&mut self) -> Option<Vec<Block>> {
        if !self.eat_str("..") {
            return None;
        }
        if self.skip_spaces() == 0 && self.peek() != Some('\n') {
            return None;
        }
        self.any_line();
        self.indented_block();
        self.blank_lines();
        Some(Vec::new())
    }

    fn header(&mut self) -> Option<Vec<Block>> {
        let start = self.pos;
        let (text, style) = match self.double_header() {
            Some(found) => found,
            None => {
                self.pos = start;
                self.single_header()?
            }
        };
        let level = match self.st.header_styles.iter().position(|s| *s == style) {
            Some(index) => index + 1,
            None => {
                self.st.header_styles.push(style);
                self.st.header_styles.len()
            }
        };
        let identifier = self.st.header_identifier(&text);
        self.st.keys.insert(
            to_key(&stringify(&text)),
            Target {
                url: format!("#{identifier}"),
                ..Target::default()
            },
        );
        Some(vec![Block::Header(
            level as i64,
            Attr {
                identifier,
                ..Attr::empty()
            },
            text,
        )])
    }

    fn adornment_run(&mut self, adornment: char) -> usize {
        let start = self.pos;
        while self.peek() == Some(adornment) {
            self.pos += 1;
        }
        self.pos - start
    }

    fn double_header(&mut self) -> Option<(Vec<Inline>, HeaderStyle)> {
        let adornment = self.peek().filter(|ch| UNDERLINE_CHARS.contains(*ch))?;
        let top = self.adornment_run(adornment);
        self.skip_spaces();
        if !self.eat('\n') {
            return None;
        }
        let line_start = self.pos;
        if self.blank_line_at(self.pos) {
            return None;
        }
        let text = self.line_inlines()?.trimmed();
        if self.pos - line_start > top {
            return None;
        }
        self.skip_spaces();
        if !self.eat('\n') {
            return None;
        }
        for _ in 0..top {
            if !self.eat(adornment) {
                return None;
            }
        }
        self.blank_lines()?;
        Some((
            text,
            HeaderStyle {
                adornment,
                overline: true,
            },
        ))
    }

    fn single_header(&mut self) -> Option<(Vec<Inline>, HeaderStyle)> {
        if matches!(self.peek(), Some(' ' | '\t' | '\n') | None) {
            return None;
        }
        let next_line = self.line_end(self.pos) + 1;
        let adornment = self
            .c
            .get(next_line)
            .copied()
            .filter(|ch| UNDERLINE_CHARS.contains(*ch))?;
        let line_start = self.pos;
        let text = self.line_inlines()?.trimmed();
        let length = self.pos - line_start;
        self.skip_spaces();
        if !self.eat('\n') {
            return None;
        }
        if self.adornment_run(adornment) < length.max(1) {
            return None;
        }
        self.blank_lines()?;
        Some((
            text,
            HeaderStyle {
                adornment,
                overline: false,
            },
        ))
    }

    fn hrule(&mut self) -> Option<Vec<Block>> {
        let adornment = self.peek().filter(|ch| UNDERLINE_CHARS.contains(*ch))?;
        if self.adornment_run(adornment) < 4 || !self.blank_line_at(self.pos) {
            return None;
        }
        self.pos = self.line_end(self.pos) + 1;
        self.blank_lines()?;
        Some(vec![Block::HorizontalRule])
    }

    fn line_block(&mut self) -> Option<Vec<Block>> {
        let mut lines = Vec::new();
        loop {
            let save = self.pos;
            if !self.eat('|') {
                break;
            }
            if self.blank_line_at(self.pos) {
                self.pos = self.line_end(self.pos) + 1;
                lines.push(String::new());
                continue;
            }
            if !self.eat(' ') {
                self.pos = save;
                break;
            }
            let mut white = String::new();
            while self.peek() == Some(' ') {
                self.pos += 1;
                white.push('\u{a0}');
            }
            let mut parts = vec![self.any_line().unwrap_or_default()];
            while self.at_indenting_space() {
                self.pos += 1;
                parts.push(self.any_line().unwrap_or_default());
            }
            lines.push(white + &parts.join(" "));
        }
        if lines.is_empty() {
            return None;
        }
        while self.blank_line_at(self.pos) {
            self.pos = self.line_end(self.pos) + 1;
        }
        let lines = lines
            .into_iter()
            .map(|line| self.parse_inline_text(&line))
            .collect();
        Some(vec![Block::LineBlock(lines)])
    }

    /// `bulletListStart`: marker width including following spaces.
    pub(super) fn bullet_start(&mut self) -> Option<usize> {
        let start = self.pos;
        let marker = self.peek().filter(|ch| "*+-".contains(*ch))?;
        if self.hrule().is_some() {
            self.pos = start;
            return None;
        }
        self.pos = start;
        let _ = marker;
        self.pos += 1;
        let white = self.skip_spaces();
        if white == 0 && self.peek() != Some('\n') {
            self.pos = start;
            return None;
        }
        Some(1 + white)
    }

    /// Any ordered-list marker: start number, style and delimiter.
    pub(super) fn any_ordered_marker(
        &mut self,
    ) -> Option<(i64, ListNumberStyle, ListNumberDelimiter)> {
        let start = self.pos;
        for delimiter in [
            ListNumberDelimiter::Period,
            ListNumberDelimiter::OneParen,
            ListNumberDelimiter::TwoParens,
        ] {
            for kind in 0..7 {
                self.pos = start;
                if delimiter == ListNumberDelimiter::TwoParens && !self.eat('(') {
                    continue;
                }
                let Some((number, style)) = self.list_number(kind) else {
                    continue;
                };
                let closing = match delimiter {
                    ListNumberDelimiter::Period => '.',
                    _ => ')',
                };
                if self.eat(closing) {
                    let delimiter = if style == ListNumberStyle::DefaultStyle
                        && delimiter == ListNumberDelimiter::Period
                    {
                        ListNumberDelimiter::DefaultDelim
                    } else {
                        delimiter
                    };
                    return Some((number, style, delimiter));
                }
            }
        }
        self.pos = start;
        None
    }

    /// One of Pandoc's number parsers, in `anyOrderedListMarker` order:
    /// decimal, `#`, roman one, lower alpha, lower roman, upper alpha,
    /// upper roman.
    fn list_number(&mut self, kind: usize) -> Option<(i64, ListNumberStyle)> {
        let ch = self.peek()?;
        match kind {
            0 => {
                let start = self.pos;
                while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                    self.pos += 1;
                }
                if self.pos == start {
                    return None;
                }
                let digits: String = self.c[start..self.pos].iter().collect();
                Some((digits.parse().unwrap_or(i64::MAX), ListNumberStyle::Decimal))
            }
            1 => self.eat('#').then_some((1, ListNumberStyle::DefaultStyle)),
            2 => match ch {
                'i' => {
                    self.pos += 1;
                    Some((1, ListNumberStyle::LowerRoman))
                }
                'I' => {
                    self.pos += 1;
                    Some((1, ListNumberStyle::UpperRoman))
                }
                _ => None,
            },
            3 if ch.is_ascii_lowercase() => {
                self.pos += 1;
                Some((ch as i64 - 'a' as i64 + 1, ListNumberStyle::LowerAlpha))
            }
            4 => self.roman(false).map(|n| (n, ListNumberStyle::LowerRoman)),
            5 if ch.is_ascii_uppercase() => {
                self.pos += 1;
                Some((ch as i64 - 'A' as i64 + 1, ListNumberStyle::UpperAlpha))
            }
            6 => self.roman(true).map(|n| (n, ListNumberStyle::UpperRoman)),
            _ => None,
        }
    }

    fn roman(&mut self, upper: bool) -> Option<i64> {
        let digit = |ch: char| -> Option<i64> {
            let ch = if upper {
                ch.is_ascii_uppercase().then(|| ch.to_ascii_lowercase())?
            } else {
                ch.is_ascii_lowercase().then_some(ch)?
            };
            match ch {
                'i' => Some(1),
                'v' => Some(5),
                'x' => Some(10),
                'l' => Some(50),
                'c' => Some(100),
                'd' => Some(500),
                'm' => Some(1000),
                _ => None,
            }
        };
        let start = self.pos;
        let mut values = Vec::new();
        while let Some(value) = self.peek().and_then(digit) {
            values.push(value);
            self.pos += 1;
        }
        if values.is_empty() {
            return None;
        }
        let mut total = 0;
        for (index, value) in values.iter().enumerate() {
            if values.get(index + 1).is_some_and(|next| next > value) {
                total -= value;
            } else {
                total += value;
            }
        }
        if total <= 0 {
            self.pos = start;
            return None;
        }
        Some(total)
    }

    /// `orderedListStart style delim`: marker width including spaces.
    fn ordered_start(
        &mut self,
        style: ListNumberStyle,
        delimiter: ListNumberDelimiter,
    ) -> Option<usize> {
        let start = self.pos;
        if delimiter == ListNumberDelimiter::TwoParens && !self.eat('(') {
            return None;
        }
        let number_start = self.pos;
        let kind = match style {
            ListNumberStyle::DefaultStyle | ListNumberStyle::Decimal | ListNumberStyle::Example => {
                0
            }
            ListNumberStyle::LowerAlpha => 3,
            ListNumberStyle::LowerRoman => 4,
            ListNumberStyle::UpperAlpha => 5,
            ListNumberStyle::UpperRoman => 6,
        };
        if self.list_number(1).is_none() {
            self.pos = number_start;
            self.list_number(kind)?;
        }
        let closing = match delimiter {
            ListNumberDelimiter::Period | ListNumberDelimiter::DefaultDelim => '.',
            _ => ')',
        };
        if !self.eat(closing) {
            self.pos = start;
            return None;
        }
        let width = self.pos - start;
        let white = self.skip_spaces();
        if white == 0 && self.peek() != Some('\n') {
            self.pos = start;
            return None;
        }
        Some(width + white)
    }

    /// Lines indented by exactly the marker width (Pandoc's `listLine`).
    fn list_line(&mut self, width: usize) -> Option<String> {
        if self.blank_line_at(self.pos) {
            return None;
        }
        if !self.indent_with(width) {
            return None;
        }
        Some(self.any_line_with_tabs().unwrap_or_default() + "\n")
    }

    /// Pandoc's `listItem`.
    fn list_item(&mut self, start: &dyn Fn(&mut Self) -> Option<usize>) -> Option<Vec<Block>> {
        let begin = self.pos;
        let width = start(self)?;
        let mut raw = self.any_line().unwrap_or_default() + "\n";
        while let Some(line) = self.list_line(width) {
            raw.push_str(&line);
        }
        loop {
            let save = self.pos;
            let Some(blanks) = self.blank_lines() else {
                break;
            };
            let mut lines = String::new();
            while let Some(line) = self.list_line(width) {
                lines.push_str(&line);
            }
            if lines.is_empty() {
                self.pos = save;
                break;
            }
            raw.push_str(&blanks);
            raw.push_str(&lines);
        }
        let save = self.pos;
        let blanks = self.blank_lines().unwrap_or_default();
        let next_item = {
            let here = self.pos;
            let found = start(self).is_some();
            self.pos = here;
            found
        };
        if !next_item && blanks.is_empty() && !self.at_eof() {
            self.pos = begin;
            return None;
        }
        if !next_item {
            self.pos = save;
            self.blank_lines();
        }
        // One blank line, however many the source has.
        raw.push('\n');
        let parsed = self.parse_blocks_text(&raw, true);
        Some(match parsed.as_slice() {
            [Block::Para(inlines)] => vec![Block::Plain(inlines.clone())],
            [
                Block::Para(inlines),
                list @ (Block::BulletList(_) | Block::OrderedList(..) | Block::DefinitionList(_)),
            ] => vec![Block::Plain(inlines.clone()), list.clone()],
            _ => parsed,
        })
    }

    fn bullet_list(&mut self) -> Option<Vec<Block>> {
        let mut items = Vec::new();
        while let Some(item) = self.list_item(&|parser: &mut Self| parser.bullet_start()) {
            items.push(item);
        }
        (!items.is_empty()).then(|| vec![Block::BulletList(compactify(items))])
    }

    fn ordered_list(&mut self) -> Option<Vec<Block>> {
        let save = self.pos;
        let (number, style, delimiter) = self.any_ordered_marker()?;
        if !matches!(self.peek(), Some(' ' | '\t')) {
            return None;
        }
        self.pos = save;
        let mut items = Vec::new();
        while let Some(item) =
            self.list_item(&|parser: &mut Self| parser.ordered_start(style, delimiter))
        {
            items.push(item);
        }
        (!items.is_empty()).then(|| {
            vec![Block::OrderedList(
                ListAttributes {
                    start: number,
                    style,
                    delimiter,
                },
                compactify(items),
            )]
        })
    }

    /// Option lists (`-v, --verbose  Description`) as definition lists
    /// whose terms are the option text in `Code`.
    fn option_list(&mut self) -> Option<Vec<Block>> {
        let mut items = Vec::new();
        while let Some(item) = self.option_item() {
            items.push(item);
            self.blank_lines();
        }
        (!items.is_empty()).then(|| vec![Block::DefinitionList(items)])
    }

    fn option_item(&mut self) -> Option<(Vec<Inline>, Vec<Vec<Block>>)> {
        let start = self.pos;
        loop {
            if !self.option() {
                self.pos = start;
                return None;
            }
            if !self.eat_str(", ") {
                break;
            }
        }
        let options: String = self.c[start..self.pos].iter().collect();
        let mut description = if self.peek() == Some('\n') {
            self.pos += 1;
            String::new()
        } else if self.skip_spaces() >= 2 && self.peek() != Some('\n') {
            self.any_line().unwrap_or_default() + "\n"
        } else {
            self.pos = start;
            return None;
        };
        while self.count_spaces(self.pos) > 0 && !self.blank_line_at(self.pos) {
            self.skip_spaces();
            description.push_str(&self.any_line().unwrap_or_default());
            description.push('\n');
        }
        if description.is_empty() {
            self.pos = start;
            return None;
        }
        let contents = self.parse_blocks_text(&(description + "\n"), false);
        Some((vec![Inline::Code(Attr::empty(), options)], vec![contents]))
    }

    /// One option: `-x`, `-x ARG`, `--long`, `--long=ARG`, `--long ARG`, `/X`.
    fn option(&mut self) -> bool {
        let start = self.pos;
        let long = self.eat_str("--");
        if long {
            let name_start = self.pos;
            while self
                .peek()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '-')
            {
                self.pos += 1;
            }
            if self.pos == name_start {
                self.pos = start;
                return false;
            }
        } else if self.eat('-') || self.eat('/') {
            if !self.peek().is_some_and(|ch| ch.is_ascii_alphanumeric()) {
                self.pos = start;
                return false;
            }
            self.pos += 1;
        } else {
            return false;
        }
        let save = self.pos;
        let separator = if long {
            self.eat('=') || self.eat(' ')
        } else {
            self.eat(' ')
        };
        if separator && !self.option_argument() {
            self.pos = save;
        }
        if !separator {
            self.pos = save;
        }
        !self
            .peek()
            .is_some_and(crate::tiki::identifiers::is_alpha_num)
    }

    fn option_argument(&mut self) -> bool {
        if self.eat('<') {
            while self.peek().is_some_and(|ch| ch != '>' && ch != '\n') {
                self.pos += 1;
            }
            return self.eat('>');
        }
        if !self.peek().is_some_and(|ch| ch.is_ascii_alphabetic()) {
            return false;
        }
        while self
            .peek()
            .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        {
            self.pos += 1;
        }
        true
    }

    fn definition_list(&mut self) -> Option<Vec<Block>> {
        let mut items = Vec::new();
        loop {
            let save = self.pos;
            let last = self.last_str_end;
            match self.definition_item() {
                Some(item) => items.push(item),
                None => {
                    self.pos = save;
                    self.last_str_end = last;
                    break;
                }
            }
        }
        (!items.is_empty()).then(|| vec![Block::DefinitionList(items)])
    }

    fn definition_item(&mut self) -> Option<(Vec<Inline>, Vec<Vec<Block>>)> {
        if self.starts_with("..") {
            return None;
        }
        let mut term = Builder::default();
        loop {
            if self.peek() == Some('\n') && !self.blank_line_at(self.pos + 1) {
                self.pos += 1;
                break;
            }
            let piece = self.inline()?;
            term.extend(piece);
        }
        if term.is_empty() {
            return None;
        }
        let raw = self.indented_block()?;
        let contents = self.parse_blocks_text(&(raw + "\n"), false);
        Some((term.trimmed(), vec![contents]))
    }

    fn para(&mut self) -> Option<Vec<Block>> {
        let mut result = Builder::default();
        let mut any = false;
        while let Some(piece) = self.inline() {
            any = true;
            result.extend(piece);
        }
        if !any {
            return None;
        }
        let mut result = result.trimmed();
        let save = self.pos;
        if !(self.eat('\n') && self.blank_lines().is_some()) {
            self.pos = save;
            if result.is_empty() {
                return Some(Vec::new());
            }
            return Some(vec![Block::Plain(result)]);
        }
        if let Some(Inline::Str(last)) = result.last_mut()
            && last.ends_with("::")
        {
            last.pop();
            let mut blocks = vec![Block::Para(result)];
            if let Some(code) = self.code_block_body() {
                blocks.push(code);
            }
            return Some(blocks);
        }
        Some(vec![Block::Para(result)])
    }
}

/// A list with any paragraph item is loose: every item's `Plain` becomes
/// `Para`. Then Pandoc's `compactify`: a lone final `Para` becomes `Plain`.
pub(super) fn compactify(mut items: Vec<Vec<Block>>) -> Vec<Vec<Block>> {
    if items
        .iter()
        .flatten()
        .any(|block| matches!(block, Block::Para(_)))
    {
        for block in items.iter_mut().flatten() {
            if let Block::Plain(inlines) = block {
                *block = Block::Para(std::mem::take(inlines));
            }
        }
    }
    let paras = items
        .iter()
        .flatten()
        .filter(|block| matches!(block, Block::Para(_)))
        .count();
    if let Some(last) = items.last_mut()
        && let Some(Block::Para(_)) = last.last()
        && paras == 1
        && let Some(Block::Para(inlines)) = last.pop()
    {
        last.push(Block::Plain(inlines));
    }
    items
}

pub(super) fn strip_trailing_newlines(text: &str) -> String {
    text.trim_end_matches('\n').to_owned()
}
