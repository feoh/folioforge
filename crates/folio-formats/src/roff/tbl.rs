//! Lexing of tbl(1) tables (`.TS` … `.TE`) as the reference man reader sees
//! them: an options line, format specifications, and rows of cells. Cell text
//! is lexed as roff by the caller.
use folio_core::model::Alignment;

/// One raw table row: cell source texts, and whether the row is a lone `_`
/// or `=` rule.
pub(super) struct RawRow {
    pub cells: Vec<RawCell>,
    pub hrule: bool,
}

/// Cell text, and whether it begins a source line (only a simple first
/// cell does), which decides whether a leading `.` or `'` is a request.
pub(super) struct RawCell {
    pub text: String,
    pub source: CellSource,
    pub line_start: bool,
}

/// Where a cell is in the source.
#[derive(Clone, Copy)]
pub(super) enum CellSource {
    /// A text block, whose text starts here.
    Block(usize),
    /// Any other cell.
    Line { start: usize, end: usize },
}

pub(super) struct RawTable {
    /// Column alignments from the first format line; `None` for column
    /// types the reference cannot convert (spans, rules).
    pub alignments: Vec<Option<Alignment>>,
    pub rows: Vec<RawRow>,
}

pub(super) struct TblError {
    pub pos: usize,
    pub message: String,
}

pub(super) struct TblLexer<'a> {
    chars: &'a [char],
    pub pos: usize,
}

impl<'a> TblLexer<'a> {
    pub fn new(chars: &'a [char], pos: usize) -> Self {
        Self { chars, pos }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        for (index, expected) in (self.pos..).zip(text.chars()) {
            if self.chars.get(index) != Some(&expected) {
                return false;
            }
        }
        true
    }

    fn at_line_start(&self) -> bool {
        self.pos == 0 || self.chars[self.pos - 1] == '\n'
    }

    fn eof_error(&self) -> TblError {
        TblError {
            pos: self.chars.len(),
            message: "unexpected end of input".into(),
        }
    }

    fn unexpected(&self) -> TblError {
        match self.peek() {
            Some(character) => TblError {
                pos: self.pos,
                message: format!("unexpected {character:?}"),
            },
            None => self.eof_error(),
        }
    }

    fn skip_spacetab(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.pos += 1;
        }
    }

    fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn skip_line(&mut self) {
        while let Some(character) = self.peek() {
            self.pos += 1;
            if character == '\n' {
                break;
            }
        }
    }

    fn at_comment(&self) -> bool {
        self.at_line_start() && self.starts_with(".\\\"")
    }

    fn skip_comments_and_space(&mut self) {
        loop {
            self.skip_whitespace();
            if self.at_comment() {
                self.skip_line();
            } else {
                break;
            }
        }
    }

    /// Lex from just after the `.TS` line through the `.TE` line.
    pub fn table(&mut self) -> Result<RawTable, TblError> {
        self.skip_comments_and_space();
        let tab = self.options()?;
        self.skip_comments_and_space();
        let mut alignments = None;
        let mut rows = Vec::new();
        loop {
            let first = self.format_spec()?;
            if alignments.is_none() {
                alignments = Some(first);
            }
            // Spacing right after the format is not a row.
            loop {
                self.skip_whitespace();
                if self.at_comment() {
                    self.skip_line();
                } else if self.starts_with(".sp")
                    && matches!(self.chars.get(self.pos + 3), Some('\n') | None)
                {
                    self.pos += 3;
                } else {
                    break;
                }
            }
            loop {
                if self.peek().is_none() {
                    return Err(self.eof_error());
                }
                if self.starts_with(".TE") {
                    self.pos += 3;
                    self.skip_spacetab();
                    if !matches!(self.peek(), Some('\n') | None) {
                        return Err(self.unexpected());
                    }
                    self.skip_line();
                    return Ok(RawTable {
                        alignments: alignments.unwrap_or_default(),
                        rows,
                    });
                }
                if self.starts_with(".T&") {
                    self.pos += 3;
                    self.skip_spacetab();
                    if self.peek() != Some('\n') {
                        return Err(self.unexpected());
                    }
                    self.pos += 1;
                    break;
                }
                if self.at_comment() {
                    self.skip_line();
                    continue;
                }
                rows.push(self.row(tab)?);
            }
        }
    }

    /// `name[(value)]` options separated by spaces or commas and ending with
    /// `;`. Without that, an optional lone `;`. Returns the cell separator.
    fn options(&mut self) -> Result<char, TblError> {
        let start = self.pos;
        let mut tab = None;
        let mut count = 0;
        loop {
            let name_start = self.pos;
            while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                self.pos += 1;
            }
            if self.pos == name_start {
                break;
            }
            let name: String = self.chars[name_start..self.pos].iter().collect();
            let save = self.pos;
            self.skip_spacetab();
            let mut value = String::new();
            if self.peek() == Some('(') {
                self.pos += 1;
                loop {
                    match self.peek() {
                        Some(')') => {
                            self.pos += 1;
                            break;
                        }
                        Some(character) => {
                            value.push(character);
                            self.pos += 1;
                        }
                        None => return Err(self.eof_error()),
                    }
                }
            } else {
                self.pos = save;
            }
            self.skip_spacetab();
            if self.peek() == Some(',') {
                self.pos += 1;
                self.skip_spacetab();
            }
            if name == "tab" && tab.is_none() {
                tab = value.chars().next();
            }
            count += 1;
        }
        self.skip_whitespace();
        if count > 0 && self.peek() == Some(';') {
            self.pos += 1;
            return Ok(tab.unwrap_or('\t'));
        }
        self.pos = start;
        if self.peek() == Some(';') {
            self.pos += 1;
        }
        Ok('\t')
    }

    /// Format lines, separated by newlines or commas, ending with `.`.
    /// Returns the first line's column alignments.
    fn format_spec(&mut self) -> Result<Vec<Option<Alignment>>, TblError> {
        let first = self.format_line()?;
        loop {
            if matches!(self.peek(), Some('\n' | ',')) {
                let save = self.pos;
                self.pos += 1;
                if self.format_line().is_err() {
                    self.pos = save;
                    break;
                }
            } else {
                break;
            }
        }
        self.skip_whitespace();
        if self.peek() != Some('.') {
            return Err(self.unexpected());
        }
        self.pos += 1;
        Ok(first)
    }

    fn format_line(&mut self) -> Result<Vec<Option<Alignment>>, TblError> {
        let mut columns = Vec::new();
        loop {
            self.skip_spacetab();
            // A single bar attached to the next column is a prefix; a
            // free-standing or double bar is a column type of its own, which
            // the reference cannot convert.
            let bars = self.chars[self.pos..]
                .iter()
                .take_while(|character| **character == '|')
                .count();
            if bars > 0 {
                self.pos += bars;
                if bars > 1 || matches!(self.peek(), Some(' ' | '\t')) {
                    columns.push(None);
                    continue;
                }
                if !self.peek().is_some_and(is_column_key) {
                    return Err(self.unexpected());
                }
            }
            let Some(key) = self.peek() else { break };
            // Free-standing digits set column separation only.
            if key.is_ascii_digit() {
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                }
                continue;
            }
            let alignment = match key {
                'l' | 'L' | 'a' | 'A' => Some(Alignment::Left),
                'c' | 'C' => Some(Alignment::Center),
                'r' | 'R' | 'n' | 'N' => Some(Alignment::Right),
                's' | 'S' | '^' | '_' | '-' | '=' => None,
                _ => break,
            };
            self.pos += 1;
            self.modifiers()?;
            columns.push(alignment);
        }
        if columns.is_empty() {
            return Err(self.unexpected());
        }
        Ok(columns)
    }

    fn modifiers(&mut self) -> Result<(), TblError> {
        loop {
            match self.peek() {
                Some(
                    'b' | 'B' | 'd' | 'D' | 'e' | 'E' | 'i' | 'I' | 't' | 'T' | 'u' | 'U' | 'x'
                    | 'X' | 'z' | 'Z' | '|',
                ) => self.pos += 1,
                Some(digit) if digit.is_ascii_digit() => self.pos += 1,
                Some('f' | 'F') => {
                    self.pos += 1;
                    match self.peek() {
                        Some('(') => self.pos = (self.pos + 3).min(self.chars.len()),
                        Some('[') => {
                            while !matches!(self.peek(), Some(']' | '\n') | None) {
                                self.pos += 1;
                            }
                            if self.peek() == Some(']') {
                                self.pos += 1;
                            }
                        }
                        Some(character) if !character.is_whitespace() && character != '.' => {
                            self.pos += 1;
                        }
                        _ => {}
                    }
                }
                Some('m' | 'M' | 'p' | 'P' | 'v' | 'V' | 'w' | 'W') => {
                    self.pos += 1;
                    if self.peek() == Some('(') {
                        // The argument runs to the first `)`.
                        while let Some(character) = self.peek() {
                            if character == '\n' {
                                return Err(self.unexpected());
                            }
                            self.pos += 1;
                            if character == ')' {
                                break;
                            }
                        }
                    } else {
                        // Unsigned only: a following `-` is a rule column.
                        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                            self.pos += 1;
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn row(&mut self, tab: char) -> Result<RawRow, TblError> {
        let block = self.starts_with("T{");
        let (text, source) = self.placed_cell(tab)?;
        let mut cells = vec![RawCell {
            text,
            source,
            line_start: !block,
        }];
        while self.peek() == Some(tab) {
            self.pos += 1;
            let (text, source) = self.placed_cell(tab)?;
            cells.push(RawCell {
                text,
                source,
                line_start: false,
            });
        }
        self.skip_spacetab();
        match self.peek() {
            Some('\n') => self.pos += 1,
            None => {}
            Some(_) => return Err(self.unexpected()),
        }
        let hrule = matches!(cells.as_slice(), [only] if only.text == "_" || only.text == "=");
        Ok(RawRow { cells, hrule })
    }

    fn placed_cell(&mut self, tab: char) -> Result<(String, CellSource), TblError> {
        let start = self.pos;
        let is_block = self.starts_with("T{");
        let text = self.cell(tab)?;
        let source = if is_block {
            CellSource::Block(start + 2)
        } else {
            let end = self.pos;
            CellSource::Line { start, end }
        };
        Ok((text, source))
    }

    fn cell(&mut self, tab: char) -> Result<String, TblError> {
        if self.starts_with("T{") {
            self.pos += 2;
            let mut text = String::new();
            loop {
                if self.starts_with("\nT}") {
                    self.pos += 3;
                    // An empty text block still counts as (blank) content.
                    if text.is_empty() {
                        text.push('\n');
                    }
                    return Ok(text);
                }
                match self.peek() {
                    Some(character) => {
                        text.push(character);
                        self.pos += 1;
                    }
                    None => return Err(self.eof_error()),
                }
            }
        }
        // Simple cells keep the character after each backslash literally.
        let mut text = String::new();
        while let Some(character) = self.peek() {
            if character == '\n' || character == tab {
                break;
            }
            self.pos += 1;
            if character == '\\' {
                match self.peek() {
                    // An escaped newline continues the cell on the next line.
                    Some('\n') => self.pos += 1,
                    Some(next) => {
                        text.push(next);
                        self.pos += 1;
                    }
                    None => {}
                }
            } else {
                text.push(character);
            }
        }
        Ok(text)
    }
}

fn is_column_key(character: char) -> bool {
    matches!(
        character,
        'l' | 'L'
            | 'a'
            | 'A'
            | 'c'
            | 'C'
            | 'r'
            | 'R'
            | 'n'
            | 'N'
            | 's'
            | 'S'
            | '^'
            | '_'
            | '-'
            | '='
    )
}
