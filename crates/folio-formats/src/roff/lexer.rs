//! Tokenizer for roff source as read by Pandoc's man reader.
//!
//! The lexer interprets only the data-defining requests (`.de`, `.ds`, simple
//! `.if`/`.ie`/`.el` conditions) and inline escapes. It never runs programs or evaluates arbitrary troff requests: everything else
//! becomes a [`Token::Control`] for the man macro parser to interpret or skip.
//! Only `.so` opens a file, through [`Includes`].
use super::includes::{Includes, OpenFiles};
use super::{compose, glyphs, tbl};
use crate::repetition::{Weigh, may_copy, weigh_text};
use folio_core::model::Alignment;
use folio_core::resource::ConversionContext;
use std::collections::HashMap;

/// Upper bound on token parts produced by macro and string expansion, so
/// self-amplifying definitions fail instead of exhausting memory.
const EXPANSION_BUDGET: usize = 1_000_000;

/// Upper bound on strings reread from their text after a one-character
/// escape (see [`Lexer::escape`]).
const MAX_REREADS: usize = 10_000;

/// Escapes that are read with what belongs to them and do nothing.
const DOES_NOTHING: &str = "BDHLNRSXZbhlovwxFMVYgkmnOszdpru";

/// Upper bound on conditions, macro definitions and tables inside each other.
const MAX_NESTING: usize = 512;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Font {
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Part {
    Str(String),
    Font(Font),
    /// `\$N` inside a macro body; replaced by the invocation's argument.
    MacroArg(usize),
}

pub(super) type Arg = Vec<Part>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Token {
    Text(Vec<Part>),
    Empty,
    Control {
        name: String,
        args: Vec<Arg>,
        /// Index of the dot in the source.
        at: usize,
    },
    Table(Table),
}

/// A tbl table whose cells have been lexed as roff.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Table {
    pub alignments: Vec<Option<Alignment>>,
    pub rows: Vec<TableRow>,
    /// Index of the dot of `.TS` in the source.
    pub at: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct TableRow {
    pub hrule: bool,
    pub cells: Vec<Vec<Token>>,
}

#[derive(Debug, Eq, PartialEq)]
pub(super) struct LexError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

/// Concatenate the literal text of line parts, dropping font changes.
pub(super) fn parts_text(parts: &[Part]) -> String {
    parts
        .iter()
        .filter_map(|part| match part {
            Part::Str(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// What the text has that is left out, and where.
#[derive(Clone, Debug)]
pub(super) enum Finding {
    /// A file to include that cannot be read, where the request ends.
    Missing(String),
    /// Markup without a meaning here, recorded only on request.
    Skipped {
        markup: String,
        /// From the recorded place to the one that Pandoc names, past a string
        /// that its text has replaced.
        replaced: Extent,
    },
}

/// The room that a piece of text takes: its line ends, and the columns after the
/// last one.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Extent {
    lines: usize,
    columns: usize,
}

impl Extent {
    fn of(text: &[char]) -> Self {
        let lines = text.iter().filter(|character| **character == '\n').count();
        let last = text.iter().rposition(|character| *character == '\n');
        Self {
            lines,
            columns: text.len() - last.map_or(0, |end| end + 1),
        }
    }

    /// The place after this text if it starts at `line` and `column`.
    pub fn after(self, (line, column): (usize, usize)) -> (usize, usize) {
        if self.lines > 0 {
            (line + self.lines, self.columns)
        } else {
            (line, column + self.columns)
        }
    }
}

/// A string that its text has replaced, to put back.
struct Replaced {
    at: usize,
    markup: Vec<char>,
    len: usize,
}

pub(super) struct Tokenized {
    pub tokens: Vec<Token>,
    pub findings: Vec<(Finding, usize)>,
    pub source: Source,
}

/// The text after the files that it includes are put into it.
pub(super) struct Source {
    chars: Vec<char>,
    /// Where a string was read again from its text, and the room of its markup,
    /// which Pandoc counts on top of that of the text.
    rereads: Vec<(usize, Extent)>,
}

impl Source {
    /// The line and the column, from 0, of each index, in one pass.
    pub fn places(&self, indexes: &[usize]) -> Vec<(usize, usize)> {
        let mut order: Vec<usize> = (0..indexes.len()).collect();
        order.sort_by_key(|&entry| indexes[entry]);
        let mut rereads = self.rereads.clone();
        rereads.sort_unstable();
        let mut rereads = rereads.into_iter().peekable();
        let mut places = vec![(0, 0); indexes.len()];
        let (mut at, mut line, mut column) = (0, 0, 0);
        for entry in order {
            let end = indexes[entry].min(self.chars.len());
            while at < end {
                while let Some((_, markup)) = rereads.next_if(|(start, _)| *start <= at) {
                    (line, column) = markup.after((line, column));
                }
                match self.chars[at] {
                    '\n' => (line, column) = (line + 1, 0),
                    // Not the tab stop of the options, in Pandoc either.
                    '\t' => column += 4 - column % 4,
                    _ => column += 1,
                }
                at += 1;
            }
            places[entry] = (line, column);
        }
        places
    }
}

/// Split a text into tokens. `notes_skipped` asks for the markup that is left out.
pub(super) fn tokenize(
    text: &str,
    notes_skipped: bool,
    context: &mut ConversionContext,
) -> Result<Tokenized, LexError> {
    let mut chars: Vec<char> = text.chars().collect();
    // The reference reader always sees one more line ending than the source
    // has, which is observable as a trailing empty line in unterminated `.nf`.
    chars.push('\n');
    let mut lexer = Lexer {
        chars,
        files: &mut Includes::new(context),
        open: OpenFiles::default(),
        is_cell_line: false,
        pos: 0,
        definitions: default_definitions(),
        font: Font::default(),
        prev_font: Font::default(),
        copy_mode: false,
        last_expression: None,
        after_conditional: false,
        group_depth: 0,
        starts_mid_line: false,
        simple_escape_end: None,
        rereads: 0,
        nesting: 0,
        budget: EXPANSION_BUDGET,
        notes_skipped,
        findings: Vec::new(),
        reread_places: Vec::new(),
        quoted: None,
    };
    let mut tokens = Vec::new();
    while !lexer.at_end() {
        lexer.token(&mut tokens)?;
    }
    Ok(Tokenized {
        tokens,
        findings: lexer.findings,
        source: Source {
            chars: lexer.chars,
            rereads: lexer.reread_places,
        },
    })
}

/// Strings predefined by the reference reader.
fn default_definitions() -> HashMap<String, Vec<Token>> {
    HashMap::from([
        ("Tm".to_owned(), single_text("\u{2122}")),
        ("lq".to_owned(), single_text("\u{201C}")),
        ("rq".to_owned(), single_text("\u{201D}")),
        ("R".to_owned(), single_text("\u{00AE}")),
    ])
}

fn single_text(text: &str) -> Vec<Token> {
    vec![Token::Text(vec![Part::Str(text.to_owned())])]
}

struct Lexer<'f, 'c> {
    chars: Vec<char>,
    pos: usize,
    /// Macros (`.de`) and strings (`.ds`) share one namespace, as in roff.
    definitions: HashMap<String, Vec<Token>>,
    font: Font,
    prev_font: Font,
    copy_mode: bool,
    last_expression: Option<bool>,
    after_conditional: bool,
    /// Open `\{` groups.
    group_depth: usize,
    /// The text does not begin a source line (later table cells).
    starts_mid_line: bool,
    files: &'f mut Includes<'c>,
    open: OpenFiles,
    /// The text is a table cell without a line end of its own.
    is_cell_line: bool,
    /// Whether to record markup that is left out.
    notes_skipped: bool,
    findings: Vec<(Finding, usize)>,
    /// See [`Source::rereads`].
    reread_places: Vec<(usize, Extent)>,
    /// What was replaced in the quoted argument that is being read.
    quoted: Option<Vec<Replaced>>,
    /// Where the last one-character escape ended.
    simple_escape_end: Option<usize>,
    rereads: usize,
    /// Conditions, macro definitions and tables that are being read.
    nesting: usize,
    budget: usize,
}

impl Lexer<'_, '_> {
    fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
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
        if self.pos == 0 {
            !self.starts_mid_line
        } else {
            self.chars[self.pos - 1] == '\n'
        }
    }

    fn error_at(&self, pos: usize, message: impl Into<String>) -> LexError {
        let mut line = 1;
        let mut column = 1;
        for &character in &self.chars[..pos.min(self.chars.len())] {
            if character == '\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        LexError {
            line,
            column,
            message: message.into(),
        }
    }

    fn end_of_input(&self) -> LexError {
        self.error_at(self.chars.len(), "unexpected end of input")
    }

    fn spend(&mut self, amount: usize) -> Result<(), LexError> {
        if amount > self.budget {
            return Err(self.error_at(self.pos, "macro or string expansion limit exceeded"));
        }
        self.budget -= amount;
        Ok(())
    }

    /// Read something that can hold more of its kind.
    fn nested<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, LexError>,
    ) -> Result<T, LexError> {
        if self.nesting == MAX_NESTING {
            return Err(self.error_at(
                self.pos,
                format!("requests are nested more than {MAX_NESTING} levels deep"),
            ));
        }
        self.nesting += 1;
        let result = read(self);
        self.nesting -= 1;
        result
    }

    fn skip_spaces(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.pos += 1;
        }
    }

    /// End of a line: a newline (consumed), end of input, or a group close
    /// `\}` (left for the group to consume).
    fn at_line_end(&self) -> bool {
        matches!(self.peek(), None | Some('\n')) || self.starts_with("\\}")
    }

    fn finish_line(&mut self) {
        if self.peek() == Some('\n') {
            self.pos += 1;
        }
    }

    fn token(&mut self, out: &mut Vec<Token>) -> Result<(), LexError> {
        if self.starts_with("\\}") {
            // A group close with no open group: the reference rejects it in
            // a macro body and otherwise stops reading the document there.
            if self.copy_mode {
                return Err(self.error_at(self.pos + 1, "unexpected '}'"));
            }
            if self.group_depth == 0 {
                self.pos = self.chars.len();
            }
            return Ok(());
        }
        if self.starts_with(".\\\"") {
            while !matches!(self.peek(), None | Some('\n')) {
                self.pos += 1;
            }
            self.finish_line();
            return Ok(());
        }
        if (self.at_line_start() || self.after_conditional)
            && matches!(self.peek(), Some('.' | '\''))
        {
            return self.control_line(out);
        }
        if self.peek() == Some('\n') {
            self.pos += 1;
            out.push(Token::Empty);
            return Ok(());
        }
        self.text_line(out)
    }

    fn text_line(&mut self, out: &mut Vec<Token>) -> Result<(), LexError> {
        if self.copy_mode && self.starts_with("\\&") {
            self.pos += 2;
            // The reference requires text after a line-initial `\&` in a
            // macro body.
            if self.peek() == Some('\n') {
                return Err(self.error_at(self.pos, "unexpected '\\n'"));
            }
        }
        let mut parts = Vec::new();
        while !self.at_line_end() {
            match self.peek() {
                Some('\\') => parts.extend(self.escape()?),
                Some(character @ (' ' | '\t' | '"')) => {
                    self.pos += 1;
                    parts.push(Part::Str(character.to_string()));
                }
                _ => parts.push(Part::Str(self.regular_text())),
            }
        }
        self.finish_line();
        let first = parts
            .iter()
            .position(|part| !matches!(part, Part::Str(text) if text.is_empty()));
        if let Some(first) = first {
            parts.drain(..first);
            out.push(Token::Text(parts));
        }
        Ok(())
    }

    fn regular_text(&mut self) -> String {
        let mut text = String::new();
        while let Some(character) = self.peek() {
            if matches!(character, '\n' | '\t' | ' ' | '\\' | '"') {
                break;
            }
            text.push(character);
            self.pos += 1;
        }
        text
    }

    /// Record markup that is left out. It is not taken back if the text is read
    /// again in another way, as in Pandoc.
    fn note_skipped(&mut self, at: usize, markup: impl FnOnce(&Self) -> String) {
        if self.notes_skipped {
            let markup = markup(self);
            let replaced = Extent::default();
            self.findings
                .push((Finding::Skipped { markup, replaced }, at));
        }
    }

    fn control_line(&mut self, out: &mut Vec<Token>) -> Result<(), LexError> {
        let at = self.pos;
        self.pos += 1;
        self.skip_spaces();
        let start = self.pos;
        while self.peek().is_some_and(char::is_alphanumeric) {
            self.pos += 1;
        }
        let name: String = self.chars[start..self.pos].iter().collect();
        match name.as_str() {
            // The rest of the line is ordinary text.
            "nop" => return Ok(()),
            "if" | "ie" | "el" | "while" => {
                return self.nested(|lexer| lexer.conditional(&name, out));
            }
            _ => {}
        }
        let request_pos = start.saturating_sub(1);
        let args = self.args()?;
        match name.as_str() {
            "" => {}
            "TS" => {
                let token = self.nested(|lexer| lexer.table(at))?;
                self.spend(token_size(&token))?;
                out.push(token);
            }
            "de" | "de1" => {
                self.nested(|lexer| lexer.macro_definition(&args, request_pos))?;
            }
            "ds" | "ds1" => self.string_definition(args, request_pos)?,
            "sp" => out.push(Token::Empty),
            "so" => {
                if let Some(path) = args.first() {
                    self.include(&parts_text(path), request_pos)?;
                }
            }
            _ => match self.definitions.get(&name) {
                Some(body) => {
                    let remaining = check_macro(body, &args, self.budget).ok_or_else(|| {
                        self.error_at(request_pos, "macro expansion limit exceeded")
                    })?;
                    out.extend(body.iter().map(|token| match token {
                        Token::Text(parts) => {
                            Token::Text(expanded_parts(parts, &args).cloned().collect())
                        }
                        other => other.clone(),
                    }));
                    self.budget = remaining;
                }
                None => out.push(Token::Control { name, args, at }),
            },
        }
        Ok(())
    }

    /// Go on with the text of a file, before the rest of this one.
    fn include(&mut self, target: &str, request: usize) -> Result<(), LexError> {
        // The line end that is added to a cell is not one of the source.
        let is_after_cell = self.is_cell_line && self.at_end();
        let at = self.pos - usize::from(is_after_cell);
        let chars = &mut self.chars;
        match self
            .files
            .insert(target, chars, request, at, &mut self.open)
        {
            Ok(true) => {
                self.pos = at;
                let is_line_ended = matches!(self.chars[at..], ['\n'] | [.., '\n', '\n']);
                if is_after_cell && is_line_ended {
                    self.chars.pop();
                }
            }
            Ok(false) => {
                let missing = Finding::Missing(target.to_owned());
                self.findings.push((missing, self.pos));
            }
            Err(message) => return Err(self.error_at(request, message)),
        }
        Ok(())
    }

    /// A tbl table starting at the line after `.TS`.
    fn table(&mut self, at: usize) -> Result<Token, LexError> {
        self.open.close_before(self.pos, self.chars.len());
        let mut table_lexer = tbl::TblLexer::new(&self.chars, self.pos);
        let raw = table_lexer.table();
        let end = table_lexer.pos;
        let raw = raw.map_err(|error| self.error_at(error.pos, error.message))?;
        self.pos = end;
        let mut rows = Vec::with_capacity(raw.rows.len());
        for row in raw.rows {
            let mut cells = Vec::with_capacity(row.cells.len());
            for cell in row.cells {
                cells.push(self.cell_tokens(&cell.text, cell.line_start, cell.source)?);
            }
            rows.push(TableRow {
                hrule: row.hrule,
                cells,
            });
        }
        Ok(Token::Table(Table {
            alignments: raw.alignments,
            rows,
            at,
        }))
    }

    /// Lex a table cell's text in a fresh lexer state: the reference does
    /// not apply strings or macros defined outside the cell.
    fn cell_tokens(
        &mut self,
        text: &str,
        line_start: bool,
        source: tbl::CellSource,
    ) -> Result<Vec<Token>, LexError> {
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let mut chars: Vec<char> = text.chars().collect();
        chars.push('\n');
        let mut lexer = Lexer {
            chars,
            files: &mut *self.files,
            open: self.open.around_part(),
            is_cell_line: matches!(source, tbl::CellSource::Line { .. }),
            pos: 0,
            definitions: default_definitions(),
            font: Font::default(),
            prev_font: Font::default(),
            copy_mode: false,
            last_expression: None,
            after_conditional: false,
            group_depth: 0,
            starts_mid_line: !line_start,
            simple_escape_end: None,
            rereads: self.rereads,
            nesting: self.nesting,
            budget: self.budget,
            // Pandoc says nothing of the text in other cells.
            notes_skipped: self.notes_skipped && matches!(source, tbl::CellSource::Block(_)),
            findings: Vec::new(),
            reread_places: Vec::new(),
            quoted: None,
        };
        let mut tokens = Vec::new();
        while !lexer.at_end() {
            lexer.token(&mut tokens)?;
        }
        self.budget = lexer.budget;
        self.rereads = lexer.rereads;
        for (finding, at) in lexer.findings {
            let at = match source {
                tbl::CellSource::Block(start) => start + at,
                tbl::CellSource::Line { end, .. } => end,
            };
            self.findings.push((finding, at));
        }
        for token in &mut tokens {
            if let Token::Control { at, .. } | Token::Table(Table { at, .. }) = token {
                let (tbl::CellSource::Block(start) | tbl::CellSource::Line { start, .. }) = source;
                *at += start;
            }
        }
        Ok(tokens)
    }

    fn args(&mut self) -> Result<Vec<Arg>, LexError> {
        let mut args = Vec::new();
        loop {
            while self.starts_with("\\\n") {
                self.pos += 2;
            }
            self.skip_spaces();
            // A trailing `\"` comment still forms one (empty) argument.
            if self.at_line_end() {
                break;
            }
            if self.peek() == Some('"') {
                let save = (self.pos, self.rereads, self.reread_places.len());
                self.quoted = Some(Vec::new());
                let arg = self.quoted_arg()?;
                let replaced = self.quoted.take().unwrap_or_default();
                if let Some(arg) = arg {
                    args.push(arg);
                    continue;
                }
                // The strings are put in again as the text is read again.
                for string in replaced.into_iter().rev() {
                    let text = string.at..string.at + string.len;
                    self.chars.splice(text, string.markup);
                }
                self.pos = save.0;
                self.rereads = save.1;
                self.reread_places.truncate(save.2);
            }
            let mut arg = Vec::new();
            while !matches!(self.peek(), None | Some(' ' | '\t' | '\n')) && !self.starts_with("\\}")
            {
                match self.peek() {
                    Some('\\') => arg.extend(self.escape()?),
                    Some('"') => {
                        self.pos += 1;
                        arg.push(Part::Str("\"".into()));
                    }
                    _ => arg.push(Part::Str(self.regular_text())),
                }
            }
            args.push(arg);
        }
        self.skip_spaces();
        self.finish_line();
        Ok(args)
    }

    /// A double-quoted argument; `""` inside it is a literal quote. Returns
    /// `None` (leaving the caller to rewind) when the line ends unclosed.
    fn quoted_arg(&mut self) -> Result<Option<Arg>, LexError> {
        self.pos += 1;
        let mut arg = Vec::new();
        loop {
            match self.peek() {
                None | Some('\n') => return Ok(None),
                Some('"') if self.peek_at(1) == Some('"') => {
                    self.pos += 2;
                    arg.push(Part::Str(if self.copy_mode { "\"\"" } else { "\"" }.into()));
                }
                Some('"') => {
                    self.pos += 1;
                    return Ok(Some(arg));
                }
                Some('\\') if self.starts_with("\\}") => return Ok(None),
                Some('\\') => arg.extend(self.escape()?),
                Some(character @ (' ' | '\t')) => {
                    self.pos += 1;
                    arg.push(Part::Str(character.to_string()));
                }
                _ => arg.push(Part::Str(self.regular_text())),
            }
        }
    }

    fn conditional(&mut self, name: &str, out: &mut Vec<Token>) -> Result<(), LexError> {
        let name_end = self.pos;
        self.skip_spaces();
        let test = if name == "el" {
            self.last_expression.map(|value| !value)
        } else {
            if self.peek() == Some('\n') {
                return Err(self.error_at(self.pos, "unexpected '\\n'"));
            }
            self.expression()
        };
        self.skip_spaces();
        // A skipped body leaves no trace, not even nested condition results.
        let saved = (
            self.definitions.clone(),
            self.font,
            self.prev_font,
            self.last_expression,
        );
        if self.starts_with("\\\n") {
            self.pos += 2;
        }
        let mut body = Vec::new();
        if self.starts_with("\\{") {
            self.pos += 2;
            if self.starts_with("\\\n") {
                self.pos += 2;
            }
            self.group_depth += 1;
            let result = loop {
                if self.starts_with("\\}") {
                    self.pos += 2;
                    break Ok(());
                }
                if self.at_end() {
                    break Err(self.end_of_input());
                }
                if let Err(error) = self.token(&mut body) {
                    break Err(error);
                }
            };
            self.group_depth -= 1;
            result?;
        } else {
            self.after_conditional = true;
            let result = if self.at_end() {
                Err(self.end_of_input())
            } else {
                self.token(&mut body)
            };
            self.after_conditional = false;
            result?;
        }
        if test.is_none() {
            self.note_skipped(name_end, |_| format!(".{name}"));
        }
        if test == Some(true) {
            out.extend(body);
        } else {
            (
                self.definitions,
                self.font,
                self.prev_font,
                self.last_expression,
            ) = saved;
        }
        Ok(())
    }

    /// Only the constant nroff/troff conditions are decided; any other
    /// condition is unknown and its body is skipped.
    fn expression(&mut self) -> Option<bool> {
        let start = self.pos;
        let mut raw = None;
        if self.peek() == Some('(') {
            // Balanced parentheses on one line; the outer pair is dropped.
            let mut depth = 0usize;
            while let Some(character) = self.peek() {
                if character == '\n' {
                    break;
                }
                self.pos += 1;
                if character == '(' {
                    depth += 1;
                } else if character == ')' {
                    depth -= 1;
                    if depth == 0 {
                        raw = Some(self.chars[start + 1..self.pos - 1].iter().collect());
                        break;
                    }
                }
            }
            if raw.is_none() {
                self.pos = start;
            }
        }
        let raw: String = raw.unwrap_or_else(|| {
            while self
                .peek()
                .is_some_and(|character| !character.is_whitespace())
            {
                self.pos += 1;
            }
            self.chars[start..self.pos].iter().collect()
        });
        let value = match raw.as_str() {
            "1" | "n" => Some(true),
            "t" => Some(false),
            _ => None,
        };
        self.last_expression = value;
        value
    }

    fn macro_definition(&mut self, args: &[Arg], request_pos: usize) -> Result<(), LexError> {
        let (name, stop) = match args {
            [name, stop, ..] => (parts_text(name), parts_text(stop)),
            [name] => (parts_text(name), ".".to_owned()),
            [] => return Err(self.error_at(request_pos, "no argument to .de")),
        };
        let was_copy_mode = std::mem::replace(&mut self.copy_mode, true);
        let mut body = Vec::new();
        let result = loop {
            if self.at_end() {
                break Err(self.end_of_input());
            }
            if self.at_macro_stop(&stop) {
                break self.args().map(|_| ());
            }
            if let Err(error) = self.token(&mut body) {
                break Err(error);
            }
        };
        self.copy_mode = was_copy_mode;
        result?;
        self.definitions.insert(name, body);
        Ok(())
    }

    fn at_macro_stop(&mut self, stop: &str) -> bool {
        if !matches!(self.peek(), Some('.' | '\'')) {
            return false;
        }
        let save = self.pos;
        self.pos += 1;
        self.skip_spaces();
        if self.starts_with(stop) {
            self.pos += stop.chars().count();
            true
        } else {
            self.pos = save;
            false
        }
    }

    fn string_definition(&mut self, args: Vec<Arg>, request_pos: usize) -> Result<(), LexError> {
        let mut args = args.into_iter();
        let Some(name) = args.next() else {
            return Err(self.error_at(request_pos, "no argument to .ds"));
        };
        let mut value = Vec::new();
        for (index, arg) in args.enumerate() {
            if index > 0 {
                value.push(Part::Str(" ".into()));
            }
            value.extend(arg);
        }
        self.spend(value.len())?;
        self.definitions
            .insert(parts_text(&name), vec![Token::Text(value)]);
        Ok(())
    }

    /// Parse one escape starting at a backslash.
    ///
    /// As observed in the reference, a string interpolated directly after a
    /// one-character escape (`\&\*S`, `\-\*S`) is reread from its plain
    /// text: its font changes are lost and escapes spelled out with glyphs
    /// such as `\[rs]` take effect.
    fn escape(&mut self) -> Result<Vec<Part>, LexError> {
        let start = self.pos;
        let after_simple = self.simple_escape_end == Some(start);
        let string = self.put_in_string_after_letter(start)?;
        let parts = self.escape_inner()?;
        if self.notes_skipped {
            self.note_skipped_escape(start, after_simple, string, &parts);
        }
        let consumed: String = self.chars[start..self.pos].iter().collect();
        let simple = consumed.chars().count() == 2
            && !matches!(
                consumed.chars().nth(1),
                Some('f' | '*' | '$' | '"' | '#' | '\n')
            );
        self.simple_escape_end = (simple && string == Extent::default()).then_some(self.pos);
        if after_simple && consumed.starts_with("\\*") {
            self.put_in(start, &parts)?;
            self.simple_escape_end = None;
            return Ok(Vec::new());
        }
        Ok(parts)
    }

    /// Replace the markup of a string from `start` to here by `text`.
    fn replace(&mut self, start: usize, text: Vec<char>) {
        let markup = &self.chars[start..self.pos];
        self.reread_places.push((start, Extent::of(markup)));
        let len = text.len();
        let markup = self.chars.splice(start..self.pos, text).collect();
        if let Some(quoted) = &mut self.quoted {
            let at = start;
            quoted.push(Replaced { at, markup, len });
        }
        self.pos = start;
    }

    /// Replace the string from `start` to here by its text, to read that again.
    fn put_in(&mut self, start: usize, parts: &[Part]) -> Result<(), LexError> {
        let reread: Vec<char> = parts_text(parts).chars().collect();
        // A self-referencing reread never terminates in the reference;
        // here it is bounded.
        self.rereads += 1;
        if self.rereads > MAX_REREADS {
            return Err(self.error_at(start, "string reread limit exceeded"));
        }
        self.spend(reread.len().max(1))?;
        self.replace(start, reread);
        Ok(())
    }

    /// Pandoc puts in a string right after the letter of an escape that does
    /// nothing before it reads what belongs to the escape, so that `\z\*k` takes
    /// the first character of the string. Returns the room of its markup.
    fn put_in_string_after_letter(&mut self, start: usize) -> Result<Extent, LexError> {
        let is_doubled = self.copy_mode && self.chars.get(start + 1) == Some(&'\\');
        let name = start + 1 + usize::from(is_doubled);
        let string = name + 1;
        let Some(&letter) = self.chars.get(name) else {
            return Ok(Extent::default());
        };
        let is_comment = matches!(letter, '"' | '#');
        // Past the limit the escape is read as it stands, which loses no text.
        if self.rereads >= MAX_REREADS
            || self.chars.get(string) != Some(&'\\')
            || self.chars.get(string + 1) != Some(&'*')
            || !is_comment && !DOES_NOTHING.contains(letter)
        {
            return Ok(Extent::default());
        }
        self.pos = string + 2;
        if self.string_name().is_none() {
            self.pos = start;
            return Ok(Extent::default());
        }
        let markup = Extent::of(&self.chars[string..self.pos]);
        self.note_unknown_string(string + 1, string);
        // Nothing of a comment is read.
        if !is_comment {
            self.pos = string + 2;
            let parts = self.string_reference(string, '*')?;
            self.put_in(string, &parts)?;
        }
        self.pos = start;
        Ok(markup)
    }

    /// Record the escape that ends here if it is one that does nothing.
    /// `string` is the room of a string that was put in after its letter.
    fn note_skipped_escape(
        &mut self,
        start: usize,
        after_simple: bool,
        string: Extent,
        parts: &[Part],
    ) {
        let is_doubled = self.copy_mode && self.chars.get(start + 1) == Some(&'\\');
        let name = start + 1 + usize::from(is_doubled && self.pos > start + 2);
        let Some(&character) = self.chars.get(name) else {
            return;
        };
        let at = match character {
            '*' => {
                // With `\\*` it is read as it stands.
                let is_put_in = after_simple && name == start + 1;
                let at = if is_put_in { start } else { name + 1 };
                self.note_unknown_string(name, at);
                return;
            }
            '(' | '[' | 'C' if matches!(parts, [Part::Str(text)] if text == "\u{FFFD}") => self.pos,
            _ if DOES_NOTHING.contains(character) => name + 1,
            _ => return,
        };
        self.note_skipped(at, |lexer| {
            // Pandoc calls `\n` by this name.
            let shown = if character == 'n' { 'm' } else { character };
            let rest = lexer.chars[name + 1..lexer.pos].iter();
            ['\\', shown].iter().chain(rest).collect()
        });
        if let Some((Finding::Skipped { replaced, .. }, _)) = self.findings.last_mut() {
            *replaced = string;
        }
    }

    /// Record the string whose `*` is at `star` if it has no definition.
    fn note_unknown_string(&mut self, star: usize, at: usize) {
        let before = std::mem::replace(&mut self.pos, star + 1);
        let string = self.string_name().unwrap_or_default();
        self.pos = before;
        if !self.definitions.contains_key(&string) {
            self.note_skipped(at, |_| format!("unknown string {string}"));
        }
    }

    fn escape_inner(&mut self) -> Result<Vec<Part>, LexError> {
        let start = self.pos;
        self.pos += 1;
        // In copy mode (macro bodies) `\\` stands for a single escape backslash.
        if self.copy_mode && self.peek() == Some('\\') && self.peek_at(1).is_some() {
            self.pos += 1;
        }
        let escape_pos = self.pos;
        let Some(character) = self.peek() else {
            return Ok(Vec::new());
        };
        if character == '$' {
            let save = self.pos;
            self.pos += 1;
            if let Some(name) = self.escape_arg() {
                return Ok(name
                    .parse::<usize>()
                    .map(|index| vec![Part::MacroArg(index)])
                    .unwrap_or_default());
            }
            if let Some(digit) = self.peek().filter(char::is_ascii_digit) {
                self.pos += 1;
                return Ok(vec![Part::MacroArg(digit as usize - '0' as usize)]);
            }
            self.pos = save;
        }
        let unexpected =
            |lexer: &Lexer| lexer.error_at(escape_pos, format!("unexpected {:?}", character));
        if matches!(character, '(' | '[') {
            let name = self.escape_arg().ok_or_else(|| unexpected(self))?;
            return Ok(vec![Part::Str(resolve_glyph(&name))]);
        }
        self.pos += 1;
        let text = |value: &str| Ok(vec![Part::Str(value.to_owned())]);
        match character {
            ' ' => text(" "),
            '"' => {
                while !matches!(self.peek(), None | Some('\n')) {
                    self.pos += 1;
                }
                Ok(Vec::new())
            }
            '#' => {
                while let Some(next) = self.peek() {
                    self.pos += 1;
                    if next == '\n' {
                        break;
                    }
                }
                Ok(Vec::new())
            }
            // A group opener is only valid right after a condition.
            '{' => Err(unexpected(self)),
            '%' | '&' | ')' | ',' | '/' | ':' | 'a' | 'c' | '\n' | '}' => Ok(Vec::new()),
            '*' => self.string_reference(escape_pos, '*'),
            '-' => text("-"),
            '.' => text("."),
            '0' => text("\u{2007}"),
            'A' => {
                let name = self.quote_arg().ok_or_else(|| unexpected(self))?;
                text(if self.definitions.contains_key(&name) {
                    "1"
                } else {
                    "0"
                })
            }
            'C' => {
                let name = self.quote_arg().ok_or_else(|| unexpected(self))?;
                Ok(vec![Part::Str(resolve_glyph(&name))])
            }
            'E' if self.copy_mode => Ok(Vec::new()),
            'E' | 'e' | '\\' => text("\\"),
            'B' | 'D' | 'H' | 'L' | 'N' | 'R' | 'S' | 'X' | 'Z' | 'b' | 'h' | 'l' | 'o' | 'v'
            | 'w' | 'x' => {
                let _ = self.quote_arg();
                Ok(Vec::new())
            }
            'F' | 'M' | 'V' | 'Y' | 'g' | 'k' | 'm' | 'n' => {
                if self.escape_arg().is_none() && !self.at_line_end() {
                    self.pos += 1;
                }
                Ok(Vec::new())
            }
            'O' => {
                if matches!(self.peek(), Some('0' | '1')) {
                    self.pos += 1;
                }
                Ok(Vec::new())
            }
            's' => {
                if self.escape_arg().is_none() {
                    self.signed_number();
                }
                Ok(Vec::new())
            }
            'z' => {
                if !self.at_end() {
                    self.pos += 1;
                }
                Ok(Vec::new())
            }
            'd' | 'p' | 'r' | 'u' => Ok(Vec::new()),
            '\'' => text("'"),
            '^' => text("\u{200A}"),
            '_' => text("_"),
            '`' => text("`"),
            'f' => self.font_escape(escape_pos),
            't' => text("\t"),
            '|' => text("\u{2006}"),
            '~' => text("\u{00A0}"),
            // An undefined escape maps to the escaped character itself.
            other => {
                let _ = start;
                Ok(vec![Part::Str(other.to_string())])
            }
        }
    }

    /// `[name]` or `(xx`, not crossing a line end.
    fn escape_arg(&mut self) -> Option<String> {
        match self.peek() {
            Some('[') => {
                let mut index = self.pos + 1;
                let mut name = String::new();
                loop {
                    match self.chars.get(index) {
                        Some(']') => break,
                        Some('\n') | None => return None,
                        Some(&character) => name.push(character),
                    }
                    index += 1;
                }
                self.pos = index + 1;
                Some(name)
            }
            Some('(') => {
                let first = self.peek_at(1).filter(|character| *character != '\n')?;
                let second = self.peek_at(2).filter(|character| *character != '\n')?;
                self.pos += 3;
                Some([first, second].iter().collect())
            }
            _ => None,
        }
    }

    /// `'text'`, not crossing a line end.
    fn quote_arg(&mut self) -> Option<String> {
        if self.peek() != Some('\'') {
            return None;
        }
        let mut index = self.pos + 1;
        let mut text = String::new();
        loop {
            match self.chars.get(index) {
                Some('\'') => break,
                Some('\n') | None => return None,
                Some(&character) => text.push(character),
            }
            index += 1;
        }
        self.pos = index + 1;
        Some(text)
    }

    fn signed_number(&mut self) {
        let save = self.pos;
        if matches!(self.peek(), Some('-' | '+')) {
            self.pos += 1;
        }
        if !self
            .peek()
            .is_some_and(|character| character.is_ascii_digit())
        {
            self.pos = save;
            return;
        }
        while self
            .peek()
            .is_some_and(|character| character.is_ascii_digit())
        {
            self.pos += 1;
        }
    }

    fn string_name(&mut self) -> Option<String> {
        let name = match self.peek()? {
            '(' => {
                let name: String = self.chars.get(self.pos + 1..self.pos + 3)?.iter().collect();
                self.pos += 3;
                name
            }
            '[' => {
                let close = self.chars[self.pos + 1..]
                    .iter()
                    .position(|character| *character == ']')?;
                let name: String = self.chars[self.pos + 1..self.pos + 1 + close]
                    .iter()
                    .collect();
                self.pos += close + 2;
                name
            }
            character => {
                self.pos += 1;
                character.to_string()
            }
        };
        Some(name)
    }

    fn string_reference(&mut self, pos: usize, escape: char) -> Result<Vec<Part>, LexError> {
        let name = self
            .string_name()
            .ok_or_else(|| self.error_at(pos, format!("unexpected {escape:?}")))?;
        match self.definitions.get(&name).map(Vec::as_slice) {
            Some([Token::Text(parts)]) if may_copy(0) && may_copy(parts.weigh()) => {
                Ok(parts.clone())
            }
            Some([Token::Text(_)]) => Err(self.error_at(pos, "string expansion limit exceeded")),
            _ => Ok(Vec::new()),
        }
    }

    fn font_escape(&mut self, pos: usize) -> Result<Vec<Part>, LexError> {
        // A string interpolated as (or inside) the font name is expanded in
        // place first: `\f\*[S]`, `\f(\*(S`, `\f[\*(S]`.
        let offset = usize::from(matches!(self.peek(), Some('(' | '[')));
        if self.chars.get(self.pos + offset) == Some(&'\\')
            && self.chars.get(self.pos + offset + 1) == Some(&'*')
        {
            let opener = self.pos;
            let start = self.pos + offset;
            self.pos = start + 2;
            let replacement: Vec<char> = parts_text(&self.string_reference(pos, 'f')?)
                .chars()
                .collect();
            if self.notes_skipped {
                self.note_skipped_escape(start, true, Extent::default(), &[]);
            }
            self.replace(start, replacement);
            self.pos = opener;
        }
        let name = match self.escape_arg() {
            Some(name) => name,
            None => {
                let character = self
                    .peek()
                    .filter(|character| character.is_alphanumeric())
                    .ok_or_else(|| self.error_at(pos, "unexpected 'f'"))?;
                self.pos += 1;
                character.to_string()
            }
        };
        let font = if name.is_empty() || name == "P" {
            self.prev_font
        } else {
            let mut font = Font::default();
            for letter in name.chars() {
                match letter.to_ascii_lowercase() {
                    'b' => font.bold = true,
                    'i' => font.italic = true,
                    'c' => font.mono = true,
                    _ => {}
                }
            }
            font
        };
        self.prev_font = self.font;
        self.font = font;
        Ok(vec![Part::Font(font)])
    }
}

fn token_size(token: &Token) -> usize {
    match token {
        Token::Text(parts) => parts.len().max(1),
        Token::Empty => 1,
        Token::Control { args, .. } => 1 + args.iter().map(Vec::len).sum::<usize>(),
        Token::Table(table) => {
            1 + table
                .rows
                .iter()
                .flat_map(|row| &row.cells)
                .flatten()
                .map(token_size)
                .sum::<usize>()
        }
    }
}

impl Weigh for Part {
    fn weigh(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Str(text) => weigh_text(text),
                Self::Font(_) | Self::MacroArg(_) => 0,
            }
    }
}

impl Weigh for Token {
    fn weigh(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Empty => 0,
                Self::Text(parts) => parts.weigh(),
                Self::Control { name, args, .. } => name.len() + args.weigh(),
                Self::Table(table) => {
                    size_of_val(table.alignments.as_slice())
                        + table
                            .rows
                            .iter()
                            .map(|row| size_of_val(row) + row.cells.weigh())
                            .sum::<usize>()
                }
            }
    }
}

/// Control lines keep their stored arguments; only text lines substitute the
/// arguments from the invocation. Both passes see the same borrowed parts.
fn expanded_parts<'a>(parts: &'a [Part], args: &'a [Arg]) -> impl Iterator<Item = &'a Part> {
    parts.iter().flat_map(|part| match part {
        Part::MacroArg(index) => index
            .checked_sub(1)
            .and_then(|index| args.get(index))
            .map_or::<&[Part], _>(&[], Vec::as_slice),
        other => std::slice::from_ref(other),
    })
}

fn check_macro(body: &[Token], args: &[Arg], mut remaining: usize) -> Option<usize> {
    for token in body {
        if let Token::Text(parts) = token {
            let mut count = 0;
            if !may_copy(size_of::<Token>()) {
                return None;
            }
            for part in expanded_parts(parts, args) {
                count += 1;
                if count > remaining || !may_copy(part.weigh()) {
                    return None;
                }
            }
            remaining = remaining.checked_sub(count.max(1))?;
        } else {
            remaining = remaining.checked_sub(token_size(token))?;
            if !may_copy(0) || !may_copy(token.weigh()) {
                return None;
            }
        }
    }
    Some(remaining)
}

/// The text of `\(xx` or `\[xx]`; U+FFFD for an unknown name.
pub(crate) fn resolve_glyph(name: &str) -> String {
    let spaced = name.replace("_u", " u");
    let mut words = spaced.split_whitespace();
    let Some(first) = words.next() else {
        return "\u{FFFD}".into();
    };
    let accents: Vec<&str> = words.collect();
    if accents.is_empty() {
        return glyphs::lookup(first)
            .or_else(|| unicode_glyph(first))
            .unwrap_or('\u{FFFD}')
            .to_string();
    }
    // A composite glyph: a base followed by accent names, normalized to NFC.
    let mut single = first.chars();
    let base = glyphs::lookup(first)
        .or_else(|| unicode_glyph(first))
        .or_else(|| single.next().filter(|_| single.next().is_none()));
    let marks: Option<Vec<char>> = accents
        .iter()
        .map(|accent| compose::accent(accent).or_else(|| unicode_glyph(accent)))
        .collect();
    match (base, marks) {
        (Some(base), Some(marks)) => compose::nfc(base, &marks),
        _ => "\u{FFFD}".into(),
    }
}

/// `uXXXX` names: `u` followed by at least four hexadecimal digits.
fn unicode_glyph(name: &str) -> Option<char> {
    let digits = name.strip_prefix('u')?;
    if digits.chars().count() <= 3 || !digits.chars().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16)
        .ok()
        .and_then(char::from_u32)
}
