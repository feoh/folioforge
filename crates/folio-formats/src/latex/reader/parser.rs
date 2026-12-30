//! Parser state, token access and the pieces every construct is built from.
use super::builder::Inlines;
use super::input::Input;
use super::macros::{Environment, Macro};
use super::tokens::{Kind, Token, lex};
use super::{Extensions, MAX_NESTING, error};
use crate::registry::FormatError;
use crate::source_place::{SourceName, missing_include};
use folio_core::model::{Block, Inline, MetaValue};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Why a construct did not parse.
#[derive(Debug)]
pub(super) enum Miss {
    /// The construct is absent or malformed here; another reading may apply.
    Here { at: usize, expected: String },
    /// A quota was exhausted.
    Fatal(FormatError),
}

pub(super) type Parsed<T> = Result<T, Miss>;

/// Where a token is, where the macro or environment that it comes from is used,
/// and whether a table cell is read: text that has no end in a cell can have one
/// when the table is read as something else.
pub(super) type ReadingPlace = (usize, usize, bool);

/// What the user is told about when the document has been read.
#[derive(Clone)]
pub(super) enum Mistake {
    /// The name of a macro that exists already.
    RepeatedDefinition(String),
    /// The path of a file that cannot be read.
    MissingInclude(String),
    /// The path of a package that is not at hand, which is no mistake.
    MissingPackage(String),
    /// A command or the start or end of an environment.
    Skipped(String),
    /// A `&` outside a table, which is read as text.
    UnescapedAmpersand,
}

/// What the user is told.
pub(super) enum Finding {
    Warning(String),
    Information(String),
    /// Markup that is passed over, and its place.
    Skipped(String, String),
}

/// Reads the text of an included file, if it can be read.
pub(super) type Include<'a> = dyn FnMut(&str) -> Option<String> + 'a;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Quote {
    Single,
    Double,
}

/// What ends inline text here besides the end of the group.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Scope {
    pub(super) quote: Option<Quote>,
    /// Inside `\item`s, where the next `\item` ends the text.
    pub(super) list: bool,
    /// Inside a table cell, where `\\\\` does not break a line.
    pub(super) cell: bool,
    /// Typewriter text, which keeps quotes and dashes as written.
    pub(super) typewriter: bool,
    /// Text of a group that `\egroup` ends.
    pub(super) marked: bool,
    /// Text of a group, also after a declaration in it.
    pub(super) grouped: bool,
    /// Blocks of a group, between which `\egroup` ends it.
    pub(super) marked_blocks: bool,
}

pub(super) struct Position {
    input: Input,
    log: usize,
    metadata: usize,
    labels: usize,
    shadowed: usize,
    mistakes: usize,
    last_expansion: usize,
    counters: Counters,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Counters {
    /// Number of the last heading, from the chapter or the section down, and
    /// how many levels of it count. A part leaves none.
    pub(super) heading: [usize; 7],
    pub(super) heading_depth: usize,
    pub(super) has_chapters: bool,
    pub(super) figures: Number,
    pub(super) tables: Number,
    pub(super) footnotes: usize,
}

/// The number of a figure, table or theorem, which starts anew in each
/// chapter.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Number {
    chapter: Option<usize>,
    count: usize,
}

impl Number {
    fn advance(&mut self, chapter: Option<usize>) {
        if self.chapter != chapter {
            *self = Self { chapter, count: 0 };
        }
        self.count += 1;
    }
}

impl std::fmt::Display for Number {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(chapter) = self.chapter {
            write!(formatter, "{chapter}.")?;
        }
        write!(formatter, "{}", self.count)
    }
}

impl Counters {
    /// The chapter that numbers now start with, if the document has any.
    fn chapter(&self) -> Option<usize> {
        (self.has_chapters && self.heading_depth > 0).then_some(self.heading[0])
    }

    pub(super) fn next_figure(&mut self) -> String {
        self.figures.advance(self.chapter());
        self.figures.to_string()
    }

    pub(super) fn next_table(&mut self) -> String {
        self.tables.advance(self.chapter());
        self.tables.to_string()
    }

    pub(super) fn next_theorem(&self, number: &mut Number) -> String {
        number.advance(self.chapter());
        number.to_string()
    }
}

/// A caption waiting for its figure or table.
#[derive(Clone, Debug, Default)]
pub(super) struct Float {
    pub(super) caption: Option<(Option<Vec<Inline>>, Vec<Inline>)>,
    pub(super) label: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TheoremStyle {
    Plain,
    Definition,
    Remark,
}

#[derive(Clone, Debug)]
pub(super) struct Theorem {
    pub(super) name: Vec<Inline>,
    pub(super) style: TheoremStyle,
    pub(super) counter: String,
}

/// Notes that may be repeated in a text of any length.
const MIN_REPEATED_NOTES: usize = 1000;

pub(super) struct Parser<'a> {
    pub(super) text: String,
    /// Where the document's own source ends in `text`.
    source_len: usize,
    pub(super) input: Input,
    /// Whether the token consumed last was a closing brace.
    pub(super) after_brace: bool,
    /// Tokens consumed while something records its source.
    log: Vec<Token>,
    pub(super) recording: usize,
    pub(super) extensions: Extensions,
    /// `\bgroup` and `\egroup`, which wrap user-defined environments.
    pub(super) group_marks: [Token; 2],
    /// Whether a figure surrounds the text.
    pub(super) in_figure: bool,
    /// Whether `\bgroup` and `{`, and `\egroup` and `}`, are the same.
    pub(super) mixes_marks: bool,
    /// Whether a mark of the other kind can have made a difference.
    pub(super) met_marks: bool,
    /// Where a `\begin` or `\end` in a table has no partner.
    pub(super) unpaired: HashSet<usize>,
    /// Whether a `\bgroup` or `\egroup` without a partner takes the groups after
    /// it with it, as in Pandoc, which loses their text.
    pub(super) marks_take_groups: bool,
    /// The environments left out because they cannot be read, by their place,
    /// and how much text each holds.
    pub(super) left_out: HashMap<usize, usize>,
    pub(super) scope: Scope,
    pub(super) macros: HashMap<String, Rc<Macro>>,
    pub(super) environments: HashMap<String, Rc<Environment>>,
    /// Definitions replaced inside the current groups, to restore at their end.
    pub(super) shadowed: Vec<(String, Option<Rc<Macro>>)>,
    pub(super) global_definition: bool,
    pub(super) switches: HashMap<String, bool>,
    pub(super) toggles: HashMap<String, bool>,
    pub(super) open_conditionals: usize,
    /// A `\fi` is known to be missing from the rest of the document.
    pub(super) unclosed_conditional: bool,
    /// Whether tokens taken out of the document are being parsed.
    pub(super) detached: bool,
    pub(super) table_cells: usize,
    /// Expansions since the last token was consumed.
    pub(super) expansion_chain: usize,
    pub(super) expanded_tokens: usize,
    /// Where in the document's own source the last macro was used.
    pub(super) last_expansion: usize,
    /// The end of the last token.
    last_end: usize,
    pub(super) enquote_depth: usize,
    pub(super) depth: usize,
    steps: usize,
    failure: Option<(usize, String)>,
    /// Positions after an opening quote that is never closed, and reading places
    /// after such a `\bgroup`.
    pub(super) hopeless_quotes: HashSet<(usize, bool)>,
    pub(super) hopeless_groups: HashSet<ReadingPlace>,
    /// Where the content of `\textcolor` or `\colorbox` is not inline text, as
    /// reading places, with what the try to read it so recorded.
    pub(super) colored_blocks: HashMap<ReadingPlace, Vec<(usize, Mistake)>>,
    /// Braces that nothing closes up to the end of the text, by their start and
    /// their place.
    unclosed_braces: HashSet<(usize, usize)>,
    /// From where on the document holds no `]`.
    last_bracket: usize,
    /// Whether the unknown command at a reading place forms a raw block.
    pub(super) raw_blocks: HashMap<ReadingPlace, bool>,
    /// Fields in the order they were set, so that a failed reading can be
    /// undone.
    pub(super) metadata: Vec<(String, MetaValue)>,
    /// Labels and the numbers they stand for, likewise.
    pub(super) labels: Vec<(String, String)>,
    pub(super) float: Float,
    pub(super) counters: Counters,
    pub(super) theorems: HashMap<String, Theorem>,
    pub(super) theorem_style: TheoremStyle,
    pub(super) theorem_counts: HashMap<String, Number>,
    pub(super) footnote_texts: HashMap<String, Vec<Block>>,
    pub(super) include: Box<Include<'a>>,
    pub(super) include_depth: usize,
    /// Start and end in `text` of each included file, with its path.
    pub(super) included_files: Vec<(usize, usize, String)>,
    /// Definitions without effect: where they are and what they are for.
    pub(super) mistakes: Vec<(usize, Mistake)>,
    /// Whether the mistakes include the commands that are passed over.
    pub(super) notes_skipped: bool,
    /// The notes of the commands that Pandoc reads as blocks before it finds
    /// that they start a paragraph, by the reading place of the first one.
    pub(super) read_twice: HashMap<ReadingPlace, Vec<(usize, Mistake)>>,
    /// The reading place of the last group that is no inline text, and the notes
    /// of what was read of it.
    pub(super) failed_group: Option<(ReadingPlace, Vec<(usize, Mistake)>)>,
    /// How many more notes may be repeated. Pandoc doubles them at each level of
    /// some commands inside each other; here they stay in proportion to the text.
    repeated_notes: usize,
    /// The last token that was read, also when it is read again.
    pub(super) last_token: Option<Token>,
}

impl<'a> Parser<'a> {
    pub(super) fn new(mut text: String, extensions: Extensions, include: Box<Include<'a>>) -> Self {
        let tokens = lex(&text, 0, text.len());
        let unpaired = super::tables::unpaired_in_tables(&text, &tokens);
        let steps = text.len().saturating_mul(64).saturating_add(20_000_000);
        let end = text.len();
        let marks = "\\bgroup \\egroup ";
        text.push_str(marks);
        let half = marks.len() / 2;
        let group_marks = [end, end + half].map(|start| lex(&text, start, start + half)[0]);
        Self {
            text,
            source_len: end,
            input: Input::new(tokens),
            after_brace: false,
            log: Vec::new(),
            recording: 0,
            extensions,
            group_marks,
            in_figure: false,
            mixes_marks: false,
            met_marks: false,
            unpaired,
            marks_take_groups: false,
            left_out: HashMap::new(),
            scope: Scope::default(),
            macros: HashMap::new(),
            environments: HashMap::new(),
            shadowed: Vec::new(),
            global_definition: false,
            switches: HashMap::new(),
            toggles: HashMap::new(),
            open_conditionals: 0,
            unclosed_conditional: false,
            detached: false,
            table_cells: 0,
            expansion_chain: 0,
            expanded_tokens: 0,
            last_expansion: 0,
            last_end: 0,
            enquote_depth: 0,
            depth: 0,
            steps,
            failure: None,
            hopeless_quotes: HashSet::new(),
            hopeless_groups: HashSet::new(),
            colored_blocks: HashMap::new(),
            unclosed_braces: HashSet::new(),
            last_bracket: usize::MAX,
            raw_blocks: HashMap::new(),
            metadata: Vec::new(),
            labels: Vec::new(),
            float: Float::default(),
            counters: Counters::default(),
            theorems: HashMap::new(),
            theorem_style: TheoremStyle::Plain,
            theorem_counts: HashMap::new(),
            footnote_texts: HashMap::new(),
            include,
            include_depth: 0,
            included_files: Vec::new(),
            mistakes: Vec::new(),
            notes_skipped: false,
            read_twice: HashMap::new(),
            failed_group: None,
            repeated_notes: end.saturating_add(MIN_REPEATED_NOTES),
            last_token: None,
        }
    }

    /// The error for input that could not be read to its end.
    pub(super) fn failure(&mut self) -> FormatError {
        let (at, expected) = self.failure.take().unwrap_or_default();
        let mut at = at.min(self.source_len);
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        let before = &self.text[..at];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        error(format!("{expected} at line {line} column {column}"))
    }

    pub(super) fn miss<T>(&mut self, expected: impl Into<String>) -> Parsed<T> {
        let mut rest = self.input.clone();
        while rest
            .peek()
            .is_some_and(|token| matches!(token.kind, Kind::Space | Kind::Newline))
        {
            rest.next();
        }
        let at = rest.peek().and(self.input.peek()).map(Token::start);
        let expected = if at.is_none() {
            "unexpected end of input".to_owned()
        } else {
            expected.into()
        };
        Err(Miss::Here {
            at: at.unwrap_or(usize::MAX),
            expected,
        })
    }

    pub(super) fn save(&self) -> Position {
        Position {
            input: self.input.clone(),
            log: self.log.len(),
            metadata: self.metadata.len(),
            labels: self.labels.len(),
            shadowed: self.shadowed.len(),
            mistakes: self.mistakes.len(),
            last_expansion: self.last_expansion,
            counters: self.counters,
        }
    }

    pub(super) fn restore(&mut self, position: Position) {
        self.input = position.input;
        self.log.truncate(position.log);
        self.metadata.truncate(position.metadata);
        self.labels.truncate(position.labels);
        self.undo_definitions(position.shadowed);
        self.last_expansion = position.last_expansion;
        self.mistakes.truncate(position.mistakes);
        self.counters = position.counters;
    }

    /// Run `parse`; if it does not apply, go back and return `None`.
    pub(super) fn attempt<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Parsed<T>,
    ) -> Parsed<Option<T>> {
        let position = self.save();
        let (scope, depth, recording) = (self.scope, self.depth, self.recording);
        match parse(self) {
            Ok(value) => Ok(Some(value)),
            Err(Miss::Here { at, expected }) => {
                self.restore(position);
                self.scope = scope;
                self.depth = depth;
                self.recording = recording;
                if self
                    .failure
                    .as_ref()
                    .is_none_or(|(furthest, _)| at >= *furthest)
                {
                    self.failure = Some((at, expected));
                }
                Ok(None)
            }
            Err(fatal) => Err(fatal),
        }
    }

    /// Run `parse` one level deeper, within the nesting quota.
    pub(super) fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        if self.depth >= MAX_NESTING {
            return Err(Miss::Fatal(error(format!(
                "document nesting exceeds {MAX_NESTING}"
            ))));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth = self.depth.saturating_sub(1);
        result
    }

    /// Run `parse` with other stop conditions.
    pub(super) fn scoped<T>(
        &mut self,
        scope: Scope,
        parse: impl FnOnce(&mut Self) -> Parsed<T>,
    ) -> Parsed<T> {
        let outer = std::mem::replace(&mut self.scope, scope);
        let result = self.nested(parse);
        self.scope = outer;
        result
    }

    /// The scope of text in its own group.
    pub(super) fn group_scope(&self) -> Scope {
        Scope {
            typewriter: self.scope.typewriter,
            cell: self.scope.cell,
            ..Scope::default()
        }
    }

    /// Run `parse` so that macro definitions in it end with it.
    pub(super) fn with_local_macros<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Parsed<T>,
    ) -> Parsed<T> {
        let mark = self.shadowed.len();
        let result = parse(self);
        self.undo_definitions(mark);
        result
    }

    /// Forget the definitions after the first `count`.
    fn undo_definitions(&mut self, count: usize) {
        while self.shadowed.len() > count {
            if let Some((name, previous)) = self.shadowed.pop() {
                match previous {
                    Some(previous) => self.macros.insert(name, previous),
                    None => self.macros.remove(&name),
                };
            }
        }
    }

    /// Where `token` is in the source, or the macro that it comes from: the text
    /// of a macro is before its use.
    pub(super) fn place(&self, token: Token) -> usize {
        let start = token.start();
        if start < self.source_len && start < self.written_from() {
            start.max(self.last_expansion)
        } else {
            start
        }
    }

    /// From where on tokens are no longer from the text of a macro. The macros in
    /// a table cell are all expanded before it is read.
    fn written_from(&self) -> usize {
        let cell_start = self.input.cell_start().unwrap_or(usize::MAX);
        self.last_expansion.min(cell_start)
    }

    pub(super) fn is_source(&self, token: Token) -> bool {
        token.start() < self.source_len
    }

    /// Where the next token is, or the use of the macro that it comes from.
    pub(super) fn next_place(&mut self) -> usize {
        if let Some(used_at) = self.input.expansion() {
            return used_at;
        }
        match self.input.peek() {
            Some(token) => self.place(token),
            None => self.input.end().unwrap_or(self.last_end),
        }
    }

    /// Where the next token is and where the macro or environment that it comes
    /// from is used: each use reads the same source with other arguments.
    pub(super) fn reading_place(&mut self) -> ReadingPlace {
        let start = self.input.peek().map_or(usize::MAX, |token| token.start());
        (start, self.next_place(), self.scope.cell)
    }

    /// Where the last consumed token ends.
    pub(super) fn last_place(&self) -> usize {
        self.last_end
    }

    /// Take note of markup that is passed over. Its place is where it ends, or
    /// where the text goes on after a macro that it comes from.
    pub(super) fn skip(&mut self, markup: String, last: Option<Token>) {
        if !self.notes_skipped || self.extensions.raw_tex {
            return;
        }
        let at = match last {
            Some(last) if self.is_source(last) && last.start() >= self.written_from() => last.end(),
            Some(_) => self.next_place(),
            None => self.last_end,
        };
        self.skip_at(markup, at);
    }

    /// Whether markup that is passed over is recorded: with `raw_tex` it is kept.
    pub(super) fn records_skipped(&self) -> bool {
        self.notes_skipped && !self.extensions.raw_tex
    }

    /// Take note of the next token, a `&` that is read as text.
    pub(super) fn note_ampersand(&mut self) {
        if self.notes_skipped {
            let at = self.next_place();
            self.mistakes.push((at, Mistake::UnescapedAmpersand));
        }
    }

    /// Remove what was recorded after the first `count` mistakes and return what
    /// it says of markup that is passed over or read as text.
    pub(super) fn take_skipped(&mut self, count: usize) -> Vec<(usize, Mistake)> {
        let mut notes = self.mistakes.split_off(count.min(self.mistakes.len()));
        notes.retain(|(_, mistake)| {
            matches!(mistake, Mistake::Skipped(_) | Mistake::UnescapedAmpersand)
        });
        notes
    }

    /// Repeat what the first reading of the markup at the next token recorded.
    pub(super) fn recall_first_reading(&mut self) {
        let place = self.reading_place();
        if let Some(notes) = self.read_twice.get(&place)
            && let Some(left) = self.repeated_notes.checked_sub(notes.len())
        {
            self.repeated_notes = left;
            self.mistakes.extend(notes.iter().cloned());
        }
    }

    /// Keep the notes of a reading that led to nothing.
    pub(super) fn keep_notes(&mut self, notes: Vec<(usize, Mistake)>) {
        if let Some(left) = self.repeated_notes.checked_sub(notes.len()) {
            self.repeated_notes = left;
            self.mistakes.extend(notes);
        }
    }

    pub(super) fn skip_at(&mut self, markup: String, at: usize) {
        if self.notes_skipped && !self.extensions.raw_tex {
            self.mistakes.push((at, Mistake::Skipped(markup)));
        }
    }

    /// What the user is told about the mistakes.
    pub(super) fn findings(&self, input: &SourceName) -> Vec<Finding> {
        let mut warnings = Vec::new();
        // The place, line and column of the last one, to count on from there.
        let mut last = (0, 0, 0);
        for (at, mistake) in &self.mistakes {
            let at = *at;
            let included = self
                .included_files
                .iter()
                .find(|(start, end, _)| (*start..=*end).contains(&at) && at > self.source_len);
            if at > self.source_len && included.is_none() {
                continue;
            }
            let start = included.map_or(0, |(start, ..)| *start);
            if last.0 < start || last.0 > at {
                last = (start, 0, 0);
            }
            let text = &self.text[last.0..at];
            let lines = text.matches('\n').count();
            let line_start = text.rfind('\n').map_or(0, |end| end + 1);
            let column = text[line_start..].chars().count();
            last = (
                at,
                last.1 + lines,
                if lines > 0 { column } else { last.2 + column },
            );
            let (_, line, column) = last;
            let place = match included {
                Some((_, _, path)) => SourceName::of_file(path.as_str()).place(line, column),
                None => input.place(line, column),
            };
            warnings.push(match mistake {
                Mistake::RepeatedDefinition(name) => Finding::Warning(format!(
                    "Macro '{name}' already defined, ignoring at {place}"
                )),
                Mistake::MissingInclude(path) => Finding::Warning(missing_include(path, &place)),
                Mistake::MissingPackage(path) => {
                    Finding::Information(missing_include(path, &place))
                }
                Mistake::Skipped(markup) => Finding::Skipped(markup.clone(), place),
                Mistake::UnescapedAmpersand => {
                    Finding::Information(format!("Parsing unescaped '&' at {place}"))
                }
            });
        }
        warnings
    }

    /// The next token as written, without expanding macros.
    pub(super) fn peek_raw(&mut self) -> Option<Token> {
        self.input.peek()
    }

    pub(super) fn next_raw(&mut self) -> Parsed<Option<Token>> {
        let Some(remaining) = self.steps.checked_sub(1) else {
            return Err(Miss::Fatal(error("input takes too many steps to read")));
        };
        self.steps = remaining;
        let token = self.input.next();
        if let Some(token) = token {
            self.expansion_chain = 0;
            self.after_brace = token.is(&self.text, '}');
            self.last_end = token.end();
            self.last_token = Some(token);
            if self.recording > 0 {
                self.log.push(token);
            }
        }
        Ok(token)
    }

    /// The next token after expanding macros and resolving conditionals.
    pub(super) fn peek(&mut self) -> Parsed<Option<Token>> {
        loop {
            let Some(token) = self.input.peek() else {
                return Ok(None);
            };
            if token.kind != Kind::Control || !self.expand(token)? {
                return Ok(Some(token));
            }
        }
    }

    pub(super) fn next(&mut self) -> Parsed<Option<Token>> {
        self.peek()?;
        self.next_raw()
    }

    pub(super) fn name(&self, token: Token) -> &str {
        token.name(&self.text)
    }

    pub(super) fn peek_name(&mut self) -> Parsed<String> {
        Ok(match self.peek()? {
            Some(token) => self.name(token).to_owned(),
            None => String::new(),
        })
    }

    pub(super) fn peek_is(&mut self, symbol: char) -> Parsed<bool> {
        Ok(self
            .peek()?
            .is_some_and(|token| token.is(&self.text, symbol)))
    }

    pub(super) fn accept(&mut self, symbol: char) -> Parsed<bool> {
        let found = self.peek_is(symbol)?;
        if found {
            self.next_raw()?;
        }
        Ok(found)
    }

    pub(super) fn accept_name(&mut self, name: &str) -> Parsed<bool> {
        let found = self
            .peek()?
            .is_some_and(|token| token.name(&self.text) == name);
        if found {
            self.next_raw()?;
        }
        Ok(found)
    }

    pub(super) fn expect(&mut self, symbol: char) -> Parsed<()> {
        if self.accept(symbol)? {
            Ok(())
        } else {
            self.unexpected()
        }
    }

    /// Whether the next token is `\bgroup` or `\egroup`, by `name`, and stands for
    /// a brace.
    pub(super) fn peek_mark(&mut self, name: &str) -> Parsed<bool> {
        let found = self
            .peek()?
            .is_some_and(|token| token.name(&self.text) == name);
        self.met_marks |= found;
        Ok(found && self.mixes_marks)
    }

    pub(super) fn open_group(&mut self) -> Parsed<()> {
        if self.peek_mark("bgroup")? {
            self.next_raw()?;
            return Ok(());
        }
        self.expect('{')
    }

    pub(super) fn close_group(&mut self) -> Parsed<()> {
        if self.peek_mark("egroup")? {
            self.next_raw()?;
            self.after_brace = true;
            return Ok(());
        }
        self.expect('}')
    }

    pub(super) fn unexpected<T>(&mut self) -> Parsed<T> {
        let text = self
            .input
            .peek()
            .map_or("", |token| token.text(&self.text))
            .to_owned();
        self.miss(format!("unexpected {text:?}"))
    }

    /// Run `parse` and return the source text it consumed.
    pub(super) fn recorded<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Parsed<T>,
    ) -> Parsed<(T, String)> {
        let (value, tokens) = self.recorded_tokens(parse)?;
        Ok((value, self.source(&tokens)))
    }

    pub(super) fn recorded_tokens<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Parsed<T>,
    ) -> Parsed<(T, Vec<Token>)> {
        let start = self.log.len();
        self.recording += 1;
        let result = parse(self);
        self.recording = self.recording.saturating_sub(1);
        let tokens = self.log[start..].to_vec();
        if self.recording == 0 {
            self.log.truncate(start);
        }
        result.map(|value| (value, tokens))
    }

    pub(super) fn source(&self, tokens: &[Token]) -> String {
        tokens.iter().map(|token| token.text(&self.text)).collect()
    }

    /// Append text that was not in the source and return its tokens.
    pub(super) fn synthesize(&mut self, text: &str) -> Vec<Token> {
        let start = self.text.len();
        self.text.push_str(text);
        lex(&self.text, start, self.text.len())
    }

    /// Consume blanks, comments and line ends, including blank lines.
    pub(super) fn skip_white(&mut self) -> Parsed<()> {
        while self
            .peek()?
            .is_some_and(|token| matches!(token.kind, Kind::Space | Kind::Newline | Kind::Comment))
        {
            self.next_raw()?;
        }
        Ok(())
    }

    pub(super) fn skip_blanks(&mut self) -> Parsed<()> {
        while self
            .peek_raw()
            .is_some_and(|token| token.kind == Kind::Space)
        {
            self.next_raw()?;
        }
        Ok(())
    }

    /// Consume blanks and comments with at most one line end. A blank line is
    /// left in place, and the result is false.
    pub(super) fn skip_spaces(&mut self) -> Parsed<bool> {
        let position = self.save();
        let mut lines = 0;
        loop {
            let written = self.peek_raw();
            let Some(token) = self.peek()? else {
                return Ok(true);
            };
            // A line that only held a definition or a switch is not blank.
            if written != Some(token) {
                lines = 0;
            }
            match token.kind {
                Kind::Space => {}
                Kind::Comment => {
                    self.next_raw()?;
                    // The line end after a comment on a line of its own is
                    // part of the comment.
                    if lines > 0
                        && self
                            .peek_raw()
                            .is_some_and(|token| token.kind == Kind::Newline)
                    {
                        self.next_raw()?;
                    }
                    continue;
                }
                Kind::Newline if lines == 0 => lines += 1,
                Kind::Newline => {
                    self.restore(position);
                    return Ok(false);
                }
                _ => return Ok(true),
            }
            self.next_raw()?;
        }
    }

    /// The tokens of a `{...}` group with macros expanded, without its braces.
    pub(super) fn group_tokens(&mut self) -> Parsed<Vec<Token>> {
        self.skip_spaces()?;
        self.expect('{')?;
        let mut depth = 0usize;
        let mut tokens = Vec::new();
        loop {
            let Some(token) = self.next()? else {
                return self.unexpected();
            };
            if token.is(&self.text, '{') {
                depth += 1;
            } else if token.is(&self.text, '}') {
                if depth == 0 {
                    return Ok(tokens);
                }
                depth -= 1;
            }
            tokens.push(token);
        }
    }

    /// The trimmed text of a `{...}` group with macros expanded.
    pub(super) fn group_text(&mut self) -> Parsed<String> {
        let tokens = self.group_tokens()?;
        Ok(self.source(&tokens).trim().to_owned())
    }

    /// The tokens of a `[...]` option, if there is one. Where its braces have no
    /// partner, `\bgroup` and `\egroup` count as braces too.
    pub(super) fn option_tokens(&mut self) -> Parsed<Option<Vec<Token>>> {
        self.attempt(|parser| {
            parser.skip_spaces()?;
            let start = parser.peek()?.map_or(0, Token::start);
            parser.expect('[')?;
            if (parser.last_bracket..parser.source_len).contains(&start) {
                return parser.miss("expected ]");
            }
            let mut brackets = 0usize;
            // The open braces, until one closes that is not open or never does.
            let mut braces = Some(Vec::new());
            let mut groups = 0isize;
            let mut marked = false;
            let mut tokens = Vec::new();
            let mut marked_end = None;
            while let Some(token) = parser.next()? {
                let name = parser.name(token);
                if token.is(&parser.text, '{') {
                    let brace = (token.start(), parser.place(token));
                    let is_closed = !parser.unclosed_braces.contains(&brace);
                    braces = braces.filter(|_| is_closed);
                    if let Some(open) = &mut braces {
                        open.push(brace);
                    }
                    groups += 1;
                } else if token.is(&parser.text, '}') {
                    braces = braces.filter(|open| !open.is_empty());
                    if let Some(open) = &mut braces {
                        open.pop();
                    }
                    groups -= 1;
                } else if parser.mixes_marks && matches!(name, "bgroup" | "egroup") {
                    groups += if name == "bgroup" { 1 } else { -1 };
                    marked = true;
                    parser.met_marks = true;
                } else if token.is(&parser.text, ']') {
                    if braces.as_ref().is_some_and(Vec::is_empty) {
                        return Ok(tokens);
                    }
                    if marked && groups == 0 && brackets == 0 {
                        marked_end = Some((parser.save(), tokens.len()));
                    }
                    brackets += 1;
                }
                if braces.is_none() && (groups < 0 || brackets > 0) {
                    break;
                }
                tokens.push(token);
            }
            if !parser.detached && parser.peek_raw().is_none() {
                parser.unclosed_braces.extend(braces.unwrap_or_default());
                if brackets == 0 {
                    parser.last_bracket = parser.last_bracket.min(start);
                }
            }
            let Some((end, count)) = marked_end else {
                return parser.unexpected();
            };
            parser.restore(end);
            tokens.truncate(count);
            Ok(tokens)
        })
    }

    pub(super) fn option_text(&mut self) -> Parsed<Option<String>> {
        Ok(self
            .option_tokens()?
            .map(|tokens| self.source(&tokens).trim().to_owned()))
    }

    /// `key=value` pairs of an option; a key alone has an empty value.
    pub(super) fn option_pairs(&mut self) -> Parsed<Vec<(String, String)>> {
        let Some(tokens) = self.option_tokens()? else {
            return Ok(Vec::new());
        };
        let mut pairs = Vec::new();
        let (mut key, mut value) = (String::new(), None::<String>);
        let mut depth = 0usize;
        let mut finish = |key: &mut String, value: &mut Option<String>| {
            let name = std::mem::take(key).trim().to_owned();
            let value = value.take().unwrap_or_default().trim().to_owned();
            let value = value
                .strip_prefix('{')
                .and_then(|inner| inner.strip_suffix('}'))
                .map_or(value.clone(), str::to_owned);
            if !name.is_empty() {
                pairs.push((name, value));
            }
        };
        for token in tokens {
            if token.kind == Kind::Comment {
                continue;
            }
            let text = token.text(&self.text);
            match text {
                "{" => depth += 1,
                "}" => depth = depth.saturating_sub(1),
                _ => {}
            }
            if depth == 0 && text == "," {
                finish(&mut key, &mut value);
            } else if depth == 0 && text == "=" && value.is_none() {
                value = Some(String::new());
            } else {
                value.as_mut().unwrap_or(&mut key).push_str(text);
            }
        }
        finish(&mut key, &mut value);
        Ok(pairs)
    }

    /// Text up to `end` exactly as written, consuming the delimiter. Tokens
    /// that contain the delimiter are split. With `open`, delimiters nest.
    pub(super) fn verbatim_until(
        &mut self,
        open: Option<char>,
        end: char,
        across_lines: bool,
    ) -> Parsed<String> {
        let mut out = String::new();
        let mut depth = 0usize;
        loop {
            let Some(token) = self.next_raw()? else {
                return self.unexpected();
            };
            if token.kind == Kind::Newline && !across_lines {
                return self.miss("unexpected end of line");
            }
            let text = token.text(&self.text);
            let mut escaped = false;
            let mut found = None;
            for (index, ch) in text.char_indices() {
                if open.is_some() && escaped {
                    escaped = false;
                } else if open.is_some() && ch == '\\' {
                    escaped = true;
                } else if open == Some(ch) {
                    depth += 1;
                } else if ch == end {
                    if depth == 0 {
                        found = Some(index);
                        break;
                    }
                    depth -= 1;
                }
            }
            let Some(index) = found else {
                out.push_str(text);
                continue;
            };
            out.push_str(&text[..index]);
            let rest = token.start() + index + end.len_utf8();
            let tokens = lex(&self.text, rest, token.end());
            if self.recording > 0 {
                self.log.pop();
                self.log.extend(lex(&self.text, token.start(), rest));
            }
            self.input.push(tokens);
            return Ok(out);
        }
    }

    /// A `{...}` group exactly as written.
    pub(super) fn verbatim_group(&mut self) -> Parsed<String> {
        self.skip_spaces()?;
        self.expect('{')?;
        self.verbatim_until(Some('{'), '}', true)
    }

    /// Take one token as a macro-style argument; of a word, its first letter.
    pub(super) fn single_token(&mut self) -> Parsed<Token> {
        let Some(token) = self.next_raw()? else {
            return self.unexpected();
        };
        if token.kind != Kind::Word {
            return Ok(token);
        }
        let first = token
            .text(&self.text)
            .chars()
            .next()
            .map_or(1, char::len_utf8);
        let split = token.start() + first;
        let head = lex(&self.text, token.start(), split)[0];
        let rest = lex(&self.text, split, token.end());
        self.input.push(rest);
        if self.recording > 0
            && let Some(last) = self.log.last_mut()
        {
            *last = head;
        }
        Ok(head)
    }

    /// Parse `tokens` on their own with `parse`, which must consume them all.
    pub(super) fn parse_tokens<T>(
        &mut self,
        tokens: Vec<Token>,
        scope: Scope,
        parse: impl FnOnce(&mut Self) -> Parsed<T>,
    ) -> Parsed<T> {
        self.parse_input(Input::new(tokens), scope, parse)
    }

    /// Parse `input` on its own with `parse`, which must consume all of it.
    pub(super) fn parse_input<T>(
        &mut self,
        input: Input,
        scope: Scope,
        parse: impl FnOnce(&mut Self) -> Parsed<T>,
    ) -> Parsed<T> {
        let outer = std::mem::replace(&mut self.input, input);
        let recording = std::mem::take(&mut self.recording);
        let detached = std::mem::replace(&mut self.detached, true);
        let result = self.scoped(scope, |parser| {
            let value = parse(parser)?;
            match parser.peek()? {
                Some(_) => parser.unexpected(),
                None => Ok(value),
            }
        });
        self.recording = recording;
        self.detached = detached;
        self.input = outer;
        result
    }

    /// Parse tokens as inlines, all of them.
    pub(super) fn inlines_of(&mut self, tokens: Vec<Token>) -> Parsed<Vec<Inline>> {
        let scope = self.group_scope();
        self.parse_tokens(tokens, scope, |parser| {
            let mut out = Inlines::default();
            parser.inlines(&mut out)?;
            parser.skip_white()?;
            Ok(out.0)
        })
    }
}
