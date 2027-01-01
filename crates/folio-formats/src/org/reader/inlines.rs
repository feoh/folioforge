//! Org objects: markup, links, notes, entities and citations.

use super::Extensions;
use super::blocks::{note_start, starts_element, starts_raw_environment};
use crate::dokuwiki::builder::{Inlines, text};
use crate::layout::blocks::stringify;
use crate::md::parser::InlineCommands;
use crate::repetition;
use crate::rst::is_uri;
use folio_core::model::{Attr, Block, Citation, CitationMode, Inline, MathType, QuoteType, Target};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

/// Markup nested deeper than this is read as text.
const MAX_DEPTH: usize = 48;
/// Reading ahead over this many characters counts as trying an object.
const SCAN: usize = 16;
/// The same for a search for the end of a line.
const COMMENT_SCAN: usize = 256;
/// The arguments of a command are looked for below its paragraph in this many
/// characters.
const MAX_ARGUMENTS: usize = 1 << 16;
/// Macros can use other macros, and themselves, this often.
const MAX_MACRO_DEPTH: usize = 16;

/// What the rest of the document says about its objects.
pub(super) struct Notes<'a> {
    pub(super) definitions: &'a HashMap<String, Vec<Block>>,
    /// The labels of notes that are put in later instead.
    pub(super) later: Option<&'a HashSet<String>>,
    /// `#+LINK` abbreviations.
    pub(super) links: &'a HashMap<String, String>,
    /// `#+MACRO` definitions.
    pub(super) macros: &'a HashMap<String, String>,
    /// How many more objects may be tried.
    pub(super) steps: &'a Cell<usize>,
}

/// Where markup may open in a text before a space or a mark in it tells.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Opening {
    AtStart,
    /// Also after a word. Pandoc forgets the last space or mark where it starts
    /// to read a part of the text by itself, and where it ends that.
    Anywhere,
}

pub(super) fn parse(
    source: &str,
    opening: Opening,
    extensions: Extensions,
    notes: &Notes<'_>,
) -> Vec<Inline> {
    let chars: Vec<char> = source.chars().collect();
    let parser = Parser::new(&chars, opening, extensions, notes, 0);
    parser.objects().trimmed().0
}

/// The text of a paragraph that ends before the line `below`. At the line ends in
/// `elements` something else would start if no object went on over them.
pub(super) fn parse_above(
    source: &str,
    below: Option<&str>,
    elements: HashSet<usize>,
    opening: Opening,
    extensions: Extensions,
    notes: &Notes<'_>,
) -> Vec<Inline> {
    let mut chars: Vec<char> = source.chars().collect();
    let own_end = chars.len();
    chars.extend(below.unwrap_or_default().chars());
    let mut parser = Parser::new(&chars[..own_end], opening, extensions, notes, 0);
    parser.below = below.map(|below| Below {
        chars: &chars,
        marks: below
            .chars()
            .filter(|ch| *ch == ']' || MARKS.contains(*ch))
            .collect(),
        least_steps: notes.steps.get() / 2,
    });
    parser.elements = elements;
    parser.objects().trimmed().0
}

/// The text after a paragraph, a heading or a table row, in which its objects
/// may end.
pub(super) struct Beyond<'a> {
    /// All text up to the end of the item, block or document.
    pub(super) chars: &'a [char],
    /// Where each closing mark is.
    pub(super) ends: &'a HashMap<String, Vec<usize>>,
    /// Where the bracket of each citation closes.
    pub(super) citation_ends: &'a HashMap<usize, usize>,
    /// Where the text ends if an object in it ends at this place.
    pub(super) end_of: &'a dyn Fn(usize) -> usize,
    /// The text is one line unless something takes in more.
    pub(super) is_line: bool,
    /// Whether the line after the one at this place is plain text.
    pub(super) goes_on: &'a dyn Fn(usize) -> bool,
}

/// Where the text in `own` ends with all of its objects.
pub(super) fn end_of_text(
    beyond: &Beyond<'_>,
    own: Range<usize>,
    is_row: bool,
    opening: Opening,
    extensions: Extensions,
    notes: &Notes<'_>,
) -> usize {
    let mut parser = Parser::new(&beyond.chars[own.clone()], opening, extensions, notes, 0);
    parser.beyond = Some((beyond, own.start));
    parser.is_checking = true;
    let mut out = Inlines::default();
    while parser.place.at < parser.chars.len() {
        if is_row && parser.peek(0) == Some('|') {
            parser.place.at += 1;
            parser.place.after_opening = Some(parser.place.at);
            continue;
        }
        parser.advance(&mut out);
    }
    if parser.is_exhausted() {
        return own.end;
    }
    own.start + parser.chars.len()
}

/// The cells of a table row. A bar inside other markup is part of the cell.
pub(super) fn cells(source: &str, extensions: Extensions, notes: &Notes<'_>) -> Vec<Vec<Inline>> {
    let mut chars: Vec<char> = source.trim_start().chars().collect();
    // Spaces after the last bar are one more cell, which is empty.
    let ends_with_bar = chars.last() == Some(&'|');
    if source.trim_end().ends_with("\\\\") {
        // The line end is a part of the line break.
        chars.push('\n');
    }
    let mut parser = Parser::new(&chars, Opening::AtStart, extensions, notes, 0);
    let mut cells = Vec::new();
    let mut cell = Inlines::default();
    parser.place.at = usize::from(chars.first() == Some(&'|'));
    parser.place.after_opening = Some(parser.place.at);
    while parser.place.at < chars.len() {
        if chars[parser.place.at] == '|' {
            parser.place.at += 1;
            parser.place.after_opening = Some(parser.place.at);
            cells.push(std::mem::take(&mut cell).trimmed().0);
            continue;
        }
        parser.advance(&mut cell);
    }
    let cell = cell.trimmed().0;
    if !cell.is_empty() || !ends_with_bar {
        cells.push(cell);
    }
    cells
}

/// The line below a paragraph, which starts another element. Code in markup can
/// close in it, and then what is around the code goes on there. If all of that
/// closes, `end_of_text` has made the line a part of the paragraph. Otherwise the
/// outermost object fails, and nothing of the line is taken in.
struct Below<'a> {
    /// The paragraph with this line.
    chars: &'a [char],
    /// The marks and closing brackets that are in this line.
    marks: HashSet<char>,
    /// With fewer steps left than this, it is not looked at any more.
    least_steps: usize,
}

/// Parts of the text that are read by themselves: by the place of their object in all
/// of the text, the mark around it, the count of line ends before them, whether it
/// is in single quotes and the last place after a space; then the count after them and
/// the last such place.
type Parts = HashMap<PartStart, (usize, Option<AfterSpace>)>;
type PartStart = (usize, Option<char>, usize, bool, Option<AfterSpace>);

/// A place right after white space, an apostrophe or a quotation in double quotes,
/// where markup cannot close. Pandoc does not tell apart the texts that it reads by
/// themselves at one depth: after `{b }`, nothing closes at the third character of
/// the next such text either, unless a space comes before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct AfterSpace {
    /// The depth of the text that it is in.
    depth: usize,
    /// The place in that text or, once all of it is read, the column in its line.
    at: usize,
}

/// Where the parser is and what came directly before.
#[derive(Clone, Debug, Default)]
struct Place {
    at: usize,
    /// Markup may open here, or anywhere as long as this is not known.
    after_opening: Option<usize>,
    after_space: Option<AfterSpace>,
    /// A word ended here, so scripts may follow but markup may not open.
    after_word: Option<usize>,
    /// The markup around this point, outermost first.
    open: Vec<char>,
    /// Line endings crossed since the last markup opened, also if that is closed.
    lines: usize,
    /// How many quotations are around this point.
    quotations: usize,
    /// One of them has single quotes. No other such one can start in it.
    in_single_quotes: bool,
}

/// A point in a search for the end of markup or of a single quotation, with all
/// that decides whether the search ends well from there on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Search {
    at: usize,
    /// Where the text ends, which can take in lines below.
    end: usize,
    mark: char,
    around: Option<char>,
    lines: usize,
    in_single_quotes: bool,
    /// Whether markup may open here, if that is known.
    after_opening: Option<bool>,
    after_space: bool,
    after_word: bool,
    /// The last place after a space if it is in another text.
    space_elsewhere: Option<AfterSpace>,
    /// How deep the search is in markup, quotations and notes, if it failed where
    /// something was nested too deeply to be read.
    nesting: Option<(usize, usize, usize)>,
}

struct Parser<'a> {
    chars: &'a [char],
    place: Place,
    extensions: Extensions,
    notes: &'a Notes<'a>,
    depth: usize,
    /// The points that searches which found no end went through. Another search
    /// that comes to one of them fails as well.
    failed: HashSet<Search>,
    /// Something was not read as an object because it is nested too deeply.
    too_deep: bool,
    /// From where on markup too deep to be read was tried by itself, by the mark
    /// around it, the lines crossed, whether it is in single quotes and the end
    /// of the text.
    tried_alone: HashMap<(Option<char>, usize, bool, usize), usize>,
    is_trying_alone: bool,
    /// Only where markup closes counts, not what is in it.
    is_checking: bool,
    /// The place where markup that was checked closes, by the points that the
    /// search for its end went through, and the text with what was taken in.
    closed: HashMap<Search, (Place, &'a [char])>,
    /// The same for markup that was tried by itself. It can hold more markup
    /// than where it stands, so its end can be another one.
    closed_alone: HashMap<Search, (Place, &'a [char])>,
    /// What was found out about parts of the text while markup was checked.
    parts: Rc<RefCell<Parts>>,
    /// Where this text starts in the one that `parts` has the places of.
    origin: usize,
    /// By the end of the text, its last closing bracket.
    last_brackets: HashMap<usize, Option<usize>>,
    /// By the end of the text, what does not occur in it from a place on.
    absent: HashMap<usize, HashMap<String, usize>>,
    /// What is known of code, by its mark, the one around it and the end of the
    /// text.
    code_ends: HashMap<(char, Option<char>, usize), CodeEnd<'a>>,
    /// By the mark and the end of the text, a place and the next one after it
    /// where that could close, or the end, and whether anything could.
    closings: HashMap<(char, usize), (usize, usize, bool)>,
    /// By the end of the text, the places in a line that were searched, and where
    /// the next line closes a label that starts with a bracket at any of them.
    bracket_labels: HashMap<usize, (Range<usize>, Option<usize>)>,
    note_depth: usize,
    source: OnceCell<Source>,
    /// The same for the text that was read before, with the end of that. Texts
    /// that take in the line below and give it up again take turns.
    other_source: (usize, OnceCell<Source>),
    /// The text that may be taken in, with the place in it where this one starts.
    beyond: Option<(&'a Beyond<'a>, usize)>,
    below: Option<Below<'a>>,
    /// The line ends that markup does not go on over, but code does.
    elements: HashSet<usize>,
    /// The innermost markup around the text, if this is a part of another one.
    mark_around: Option<char>,
    /// The text is a part of another one that is read by itself.
    is_part: bool,
    /// The text ends where a paragraph would.
    is_affix: bool,
}

/// Where code closes that starts in some part of a line.
#[derive(Clone)]
struct CodeEnd<'a> {
    starts: Range<usize>,
    /// Its closing mark in the next line, and the text with what was taken in for
    /// it. Without this it does not close.
    end: Option<(usize, &'a [char])>,
}

/// The text of a parser as a string.
struct Source {
    /// The character that it starts with. Text that grows is not copied again
    /// from its start.
    from: usize,
    text: String,
    /// Where each character is in it.
    places: Vec<usize>,
    /// There are percent signs. A command that takes one for a comment looks for
    /// the end of the line, maybe in vain.
    has_comments: bool,
    commands: InlineCommands,
}

fn attr(classes: &[&str]) -> Attr {
    Attr {
        classes: classes.iter().map(|class| (*class).to_owned()).collect(),
        ..Attr::empty()
    }
}

/// White space that separates words; Unicode spaces are ordinary text.
fn is_space(ch: char) -> bool {
    ch.is_ascii_whitespace()
}

/// The column after this text, from 0. Pandoc counts tabs in a text that it reads by
/// itself with a tab stop of 4, whatever the options say.
fn column(text: &[char]) -> usize {
    text.iter().fold(0, |column, ch| next_column(column, *ch))
}

fn next_column(column: usize, ch: char) -> usize {
    match ch {
        '\t' => (column / 4 + 1) * 4,
        _ => column + 1,
    }
}

/// The place in the first line of a text where its column is this one.
fn place_of_column(text: &[char], wanted: usize) -> Option<usize> {
    let mut column = 0;
    let line = text.iter().take_while(|ch| **ch != '\n');
    let passed = line.take_while(|ch| {
        let is_before = column < wanted;
        column = if is_before {
            next_column(column, **ch)
        } else {
            column
        };
        is_before
    });
    let place = passed.count();
    (column == wanted).then_some(place)
}

fn is_blank(ch: Option<char>) -> bool {
    ch.is_none_or(is_space)
}

impl<'a> Parser<'a> {
    fn new(
        chars: &'a [char],
        opening: Opening,
        extensions: Extensions,
        notes: &'a Notes<'a>,
        depth: usize,
    ) -> Self {
        Self {
            chars,
            place: Place {
                after_opening: (opening == Opening::AtStart).then_some(0),
                ..Place::default()
            },
            extensions,
            notes,
            depth,
            failed: HashSet::new(),
            too_deep: false,
            tried_alone: HashMap::new(),
            is_trying_alone: false,
            is_checking: false,
            closed: HashMap::new(),
            closed_alone: HashMap::new(),
            parts: Rc::default(),
            origin: 0,
            last_brackets: HashMap::new(),
            absent: HashMap::new(),
            code_ends: HashMap::new(),
            closings: HashMap::new(),
            bracket_labels: HashMap::new(),
            note_depth: 0,
            source: OnceCell::new(),
            other_source: (0, OnceCell::new()),
            beyond: None,
            below: None,
            elements: HashSet::new(),
            mark_around: None,
            is_part: false,
            is_affix: false,
        }
    }

    /// Give up an object, and with it the text that it took in.
    fn go_back(&mut self, place: Place, chars: &'a [char]) {
        self.place = place;
        self.set_chars(chars);
    }

    /// Go on with more or less of the same text.
    fn set_chars(&mut self, chars: &'a [char]) {
        let before = self.chars.len();
        if before == chars.len() {
            return;
        }
        self.chars = chars;
        let (end, source) = std::mem::take(&mut self.other_source);
        self.other_source = (before, std::mem::take(&mut self.source));
        if end == chars.len() {
            self.source = source;
        }
    }

    /// Whether the line below is a part of the text for now.
    fn is_in_line_below(&self) -> bool {
        let below = self.below.as_ref();
        below.is_some_and(|below| self.chars.len() == below.chars.len())
    }

    /// Take in the text below up to an object's end at `place`.
    fn go_on_to(&mut self, place: usize) {
        let Some((beyond, start)) = self.beyond else {
            return;
        };
        let end = (beyond.end_of)(place);
        self.spend((end - start - self.chars.len()) / SCAN + 1);
        self.set_chars(&beyond.chars[start..end]);
    }

    /// Take in the line below a text of one line: any line after a line break,
    /// and plain text inside of markup.
    fn take_line_below(&mut self, after_break: bool) {
        if let Some((beyond, start)) = self.beyond
            && beyond.is_line
            && start + self.chars.len() < beyond.chars.len()
            && (after_break || (beyond.goes_on)(start + self.chars.len()))
            && !self.is_exhausted()
        {
            self.go_on_to(start + self.chars.len() + 1);
        }
    }

    /// Find the end of an object, also below this text.
    fn find_end(&mut self, from: usize, mark: &str) -> Option<usize> {
        if let Some(found) = self.find(from, mark) {
            return Some(found);
        }
        let (beyond, start) = self.beyond?;
        let places = beyond.ends.get(mark)?;
        let own_end = start + self.chars.len();
        let place = *places.get(places.partition_point(|place| *place < own_end))?;
        if self.is_exhausted() || place + mark.len() > beyond.chars.len() {
            return None;
        }
        self.go_on_to(place);
        self.find(from, mark)
    }

    /// Take in the line below a paragraph for code in markup that this mark ends.
    fn take_line_for_code(&mut self, mark: char, around: Option<char>) {
        if around.is_none() || self.is_in_line_below() {
            return;
        }
        let steps = self.notes.steps.get();
        let below = self.below.as_ref();
        if let Some(below) = below.filter(|below| below.marks.contains(&mark))
            && steps > below.least_steps
        {
            self.set_chars(below.chars);
        }
    }

    /// Take in the next line if it has this mark, which ends code or a label.
    fn take_line_with(&mut self, mark: char) {
        let Some((beyond, start)) = self.beyond else {
            return;
        };
        let below = &beyond.chars[start + self.chars.len()..];
        let end = below
            .iter()
            .skip(1)
            .position(|ch| *ch == mark || *ch == '\n')
            .map(|length| length + 1);
        self.spend(end.unwrap_or(below.len()) / SCAN);
        if let Some(end) = end.filter(|end| below[*end] == mark)
            && !self.is_exhausted()
        {
            self.go_on_to(start + self.chars.len() + end);
        }
    }

    /// Take in the lines below that have the arguments of the command here.
    fn take_arguments(&mut self) {
        let Some((beyond, start)) = self.beyond else {
            return;
        };
        let at = self.place.at;
        let own = &self.chars[at..];
        let is_open = |open: char, close: char| {
            let count = |mark| own.iter().filter(|ch| **ch == mark).count();
            count(open) > count(close)
        };
        self.spend(own.len() / SCAN);
        let own_end = start + self.chars.len();
        let closes_below = |mark: &str| {
            let last = beyond.ends.get(mark).and_then(|places| places.last());
            last.is_some_and(|last| *last >= own_end)
        };
        let goes_on =
            is_open('{', '}') && closes_below("}") || is_open('[', ']') && closes_below("]");
        if self.is_exhausted() || !goes_on {
            return;
        }
        let below = &beyond.chars[start + at..];
        let text: String = below[..below.len().min(MAX_ARGUMENTS)].iter().collect();
        self.spend(text.len() / 4);
        if let Some(length) = InlineCommands::new(&text).length(&text, 0) {
            let command = text[..length].trim_end_matches(is_space);
            let length = command.chars().count();
            if length > own.len() {
                self.go_on_to(start + at + length - 1);
            }
        }
    }

    /// Take in the line below if it starts with an argument of the command here,
    /// which is `source` so far: digits, or one in brackets, which the label of a
    /// note can be, or whatever comes next if the command cannot do without.
    fn take_argument_below(&mut self, source: Option<&str>) -> bool {
        let at = self.place.at;
        let name = self.chars[at + 1..].iter();
        let length = match source {
            Some(source) => source.chars().count(),
            None => 1 + name.take_while(|ch| ch.is_ascii_alphabetic()).count(),
        };
        let is_last = self.chars[at + length..].iter().all(|ch| is_space(*ch));
        let Some((beyond, start)) = self.beyond.filter(|_| is_last) else {
            return false;
        };
        let below = &beyond.chars[start + self.chars.len()..];
        let argument = below.iter().take_while(|ch| is_space(**ch)).count();
        self.spend(argument / SCAN);
        let is_next = !below[..argument].iter().skip(1).any(|ch| *ch == '\n');
        let is_argument = below
            .get(argument)
            .is_some_and(|ch| *ch == '[' || ch.is_ascii_digit());
        if argument == below.len() || source.is_some() && !(is_next && is_argument) {
            return false;
        }
        let line = below[argument..].iter().position(|ch| *ch == '\n');
        let mut below_end = argument + line.unwrap_or(below.len() - argument);
        let count = |mark| {
            let line = below[argument..below_end].iter();
            line.filter(|ch| **ch == mark).count()
        };
        let closings = beyond.ends.get("}").and_then(|places| places.last());
        let line_end = start + self.chars.len() + below_end;
        if count('{') > count('}') && closings.is_some_and(|last| *last >= line_end) {
            below_end = below.len().min(below_end + MAX_ARGUMENTS);
        }
        let end = self.chars.len() + below_end;
        let text: String = beyond.chars[start + at..start + end].iter().collect();
        self.spend(text.len() / 4);
        let whole = InlineCommands::new(&text).length(&text, 0);
        let whole = whole.map_or(0, |length| {
            text[..length].trim_end_matches(is_space).chars().count()
        });
        if whole <= length || self.is_exhausted() {
            return false;
        }
        self.go_on_to(start + at + whole - 1);
        true
    }

    /// The TeX command here with its arguments.
    fn command_source(&mut self) -> Option<String> {
        let at = self.place.at;
        if self.source.get().is_some_and(|source| at < source.from) {
            self.source = OnceCell::new();
        }
        let Source {
            from,
            text,
            places,
            has_comments,
            commands,
        } = self.source_text();
        let start = places[at - from];
        let length = commands.length(text, start);
        if length.is_none() && *has_comments {
            self.spend((text.len() - start) / COMMENT_SCAN);
        }
        // Blanks after the command are read as text.
        let source = text[start..start + length?].trim_end_matches(is_space);
        Some(source.to_owned())
    }

    fn source_text(&self) -> &Source {
        self.source.get_or_init(|| {
            let from = self.place.at;
            let text: String = self.chars[from..].iter().collect();
            Source {
                from,
                places: text.char_indices().map(|(place, _)| place).collect(),
                has_comments: text.contains('%'),
                commands: InlineCommands::new(&text),
                text,
            }
        })
    }

    /// Read one object. What is none is text, so this always moves on.
    fn advance(&mut self, out: &mut Inlines) {
        let before = self.place.at;
        match self.object() {
            Some(object) if self.place.at > before => out.append(object),
            _ => {
                self.place.at = before + 1;
                out.append(Inlines::str(self.chars[before]));
            }
        }
    }

    fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.place.at + offset).copied()
    }
    fn starts(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(offset, ch)| self.peek(offset) == Some(ch))
    }
    fn find(&mut self, from: usize, text: &str) -> Option<usize> {
        let end = self.chars.len();
        let absent = self.absent.get(&end).and_then(|absent| absent.get(text));
        if absent.is_some_and(|absent| from >= *absent) {
            return None;
        }
        let pattern: Vec<char> = text.chars().collect();
        let from = from.min(self.chars.len());
        let found = self.chars[from..]
            .windows(pattern.len())
            .position(|window| window == pattern);
        self.spend(found.unwrap_or(self.chars.len() - from) / SCAN);
        if found.is_none() {
            let absent = self.absent.entry(end).or_default();
            absent.insert(text.to_owned(), from);
        }
        found.map(|offset| from + offset)
    }
    fn slice(&self, from: usize, to: usize) -> String {
        self.chars[from..to].iter().collect()
    }
    fn spend(&self, steps: usize) {
        self.notes
            .steps
            .set(self.notes.steps.get().saturating_sub(steps));
    }
    fn is_exhausted(&self) -> bool {
        self.notes.steps.get() == 0
    }

    /// Read a part of the text that Pandoc reads by itself. It starts at `from`, if
    /// it stands in the text like this.
    fn nested(&mut self, source: &str, from: Option<usize>) -> Inlines {
        self.place.after_opening = None;
        if self.is_checking {
            self.check_parts(&[source], from, false);
            return Inlines::default();
        }
        if self.depth >= MAX_DEPTH {
            return Inlines::str(source);
        }
        self.part(source, from, false)
    }

    fn part(&mut self, source: &str, from: Option<usize>, is_affix: bool) -> Inlines {
        let chars: Vec<char> = source.chars().collect();
        let depth = self.depth + 1;
        let opening = Opening::Anywhere;
        let mut parser = Parser::new(&chars, opening, self.extensions, self.notes, depth);
        if let Some(from) = from {
            parser.parts = Rc::clone(&self.parts);
            parser.origin = self.origin + from;
        }
        parser.is_part = true;
        parser.is_affix = is_affix;
        parser.is_checking = self.is_checking;
        // The text around a key has its own quotations.
        parser.place.in_single_quotes = self.place.in_single_quotes && !is_affix;
        parser.mark_around = self.innermost_mark();
        parser.place.lines = self.place.lines;
        parser.place.after_space = self.place.after_space;
        if let Some(space) = self.place.after_space
            && space.depth == depth
        {
            let place = place_of_column(&chars, space.at);
            parser.place.after_space = place.map(|at| AfterSpace { depth, at });
        }
        let space_before = parser.place.after_space;
        let mut out = Inlines::default();
        // The text of an affix ends where a paragraph would.
        while parser.place.at < chars.len() {
            if !is_affix {
                parser.advance(&mut out);
            } else if let Some(object) = parser.object() {
                out.append(object);
            } else {
                break;
            }
        }
        self.place.lines = parser.place.lines;
        if let Some(space) = parser.place.after_space
            && parser.place.after_space != space_before
        {
            // A place in a later line counts for nothing: the next text that has such
            // a line comes to another space before.
            let text = &chars[..space.at.min(chars.len())];
            self.place.after_space = if space.depth == depth {
                let at = (!text.contains(&'\n')).then(|| column(text));
                at.map(|at| AfterSpace { depth, at })
            } else {
                Some(space)
            };
        }
        out
    }

    /// Count the line ends in parts of the object here without reading them for
    /// good. Each object is looked at only once for that: to do it again for the
    /// markup around it would double the work at every level.
    fn check_parts(&mut self, sources: &[&str], from: Option<usize>, is_affix: bool) {
        let around = self.innermost_mark();
        let changes = |ch: char| is_space(ch) || "*/+_{'\"".contains(ch);
        let changes_nothing = |source: &&str| !source.contains(changes);
        if around.is_none() || self.depth >= MAX_DEPTH || sources.iter().all(changes_nothing) {
            return;
        }
        let before = self.place.lines;
        let at = self.origin + self.place.at;
        let after_space = self.place.after_space;
        let key = (at, around, before, self.place.in_single_quotes, after_space);
        let known = self.parts.borrow().get(&key).copied();
        if let Some((lines, after_space)) = known {
            self.place.lines = lines;
            self.place.after_space = after_space;
            return;
        }
        for source in sources {
            self.part(source, from, is_affix);
        }
        let end = (self.place.lines, self.place.after_space);
        self.parts.borrow_mut().insert(key, end);
    }

    /// Read all of the text.
    fn objects(mut self) -> Inlines {
        let mut out = Inlines::default();
        while self.place.at < self.chars.len() {
            self.advance(&mut out);
        }
        out
    }

    /// A character that stands for itself can still make room for markup.
    fn note_character(&mut self, ch: char) {
        if "-\t ('\"{\u{200b}".contains(ch) {
            self.place.after_opening = Some(self.place.at);
        }
        if is_space(ch) {
            self.note_space();
        }
    }

    /// Markup cannot close here.
    fn note_space(&mut self) {
        self.place.after_space = Some(AfterSpace {
            depth: self.depth,
            at: self.place.at,
        });
    }

    fn is_after_space(&self) -> bool {
        self.place.after_space
            == Some(AfterSpace {
                depth: self.depth,
                at: self.place.at,
            })
    }

    fn object(&mut self) -> Option<Inlines> {
        let start = self.place.clone();
        let chars = self.chars;
        if self.peek(0).is_none()
            && (!self.place.open.is_empty() || self.place.quotations > 0 || self.note_depth > 0)
        {
            self.take_line_below(false);
        }
        let ch = self.peek(0)?;
        self.spend(1);
        if ch == '\n' {
            if self.is_affix && self.ends_paragraph() {
                return None;
            }
            self.place.lines += 1;
            let ends_markup = self.place.lines > 1 || self.elements.contains(&start.at);
            // The text around a key is in the markup around the citation.
            let is_marked_up =
                !self.place.open.is_empty() || self.is_affix && self.mark_around.is_some();
            if is_marked_up && ends_markup {
                self.place = start;
                return None;
            }
            self.place.at += 1;
            if self.peek(0) == Some(' ') {
                while matches!(self.peek(0), Some(' ' | '\t')) {
                    self.place.at += 1;
                }
            }
            self.place.after_opening = Some(self.place.at);
            self.note_space();
            return Some(Inlines::one(Inline::SoftBreak));
        }
        if ch == '\t' && self.extensions.preserve_tabs {
            self.place.at += 1;
            self.place.after_opening = Some(self.place.at);
            self.note_space();
            return Some(Inlines::str("\t"));
        }
        if is_space(ch) {
            while self.peek(0).is_some_and(|ch| is_space(ch) && ch != '\n') {
                self.place.at += 1;
            }
            self.place.after_opening = Some(self.place.at);
            self.note_space();
            return Some(Inlines::one(Inline::Space));
        }
        if !self.is_exhausted()
            && let Some(object) = self.markup_object(ch)
        {
            let is_outermost = self.nesting() == (0, 0, 0);
            if !is_outermost || !self.is_in_line_below() {
                return Some(object);
            }
            // The paragraph ends before that line, whatever is found there, so
            // nothing that was found with it counts any more.
            self.go_back(start.clone(), chars);
            self.below = None;
            self.failed.clear();
            self.closed.clear();
            self.closed_alone.clear();
            self.code_ends.clear();
            if let Some(object) = self.markup_object(ch) {
                return Some(object);
            }
        }
        self.go_back(start, chars);
        if !is_special(ch) {
            let from = self.place.at;
            while self
                .peek(0)
                .is_some_and(|ch| !is_special(ch) && !is_space(ch))
            {
                self.place.at += 1;
            }
            self.place.after_word = Some(self.place.at);
            return Some(Inlines::str(self.slice(from, self.place.at)));
        }
        if self.extensions.special_strings() {
            for (source, special) in [("...", "…"), ("---", "—"), ("--", "–")] {
                if self.starts(source) {
                    self.place.at += source.len();
                    self.note_character(ch);
                    return Some(Inlines::str(special));
                }
            }
        }
        self.place.at += 1;
        self.note_character(ch);
        if ch == '\'' && self.extensions.smart_quotes() {
            self.note_space();
            return Some(Inlines::str("’"));
        }
        Some(Inlines::str(ch))
    }

    /// Whether a paragraph would end at the line end here.
    fn ends_paragraph(&self) -> bool {
        let below = &self.chars[self.place.at + 1..];
        let length = below.iter().position(|ch| *ch == '\n');
        let line: String = below[..length.unwrap_or(below.len())].iter().collect();
        self.spend(line.len() / SCAN);
        // A marker at the very end of the text has no space or line end after it.
        let is_marker = line
            .chars()
            .all(|ch| ch.is_alphanumeric() || "+-#:.)".contains(ch));
        if length.is_none() && (line.trim().is_empty() || is_marker) {
            return false;
        }
        starts_element(&line, self.extensions)
            || starts_raw_environment(&line)
            || note_start(&line).is_some()
    }

    fn markup_object(&mut self, ch: char) -> Option<Inlines> {
        match ch {
            '*' | '/' | '+' if self.extensions.emphasis => self.emphasis(ch),
            '=' | '~' if self.extensions.emphasis => self.verbatim(ch),
            '_' => {
                let start = self.place.clone();
                let chars = self.chars;
                if let Some(object) = self.script(ch) {
                    return Some(object);
                }
                self.go_back(start, chars);
                self.extensions.emphasis.then(|| self.emphasis(ch))?
            }
            '^' => self.script(ch),
            '[' => self
                .citation()
                .or_else(|| self.note())
                .or_else(|| self.link()),
            '<' => self.angle_link().or_else(|| self.target()),
            '\\' => self.command(),
            '$' => self.dollar_math(),
            '@' => self.export_snippet(),
            '{' => self.macro_call(),
            '"' | '\'' if self.extensions.smart_quotes() => self.quotation(ch),
            _ if is_special(ch) || self.place.after_word == Some(self.place.at) => None,
            _ => self
                .bare_citation()
                .or_else(|| self.plain_link())
                .or_else(|| self.source()),
        }
    }

    fn innermost_mark(&self) -> Option<char> {
        self.place.open.last().copied().or(self.mark_around)
    }

    /// Whether markup may open here with the next character.
    fn opens(&self) -> bool {
        self.place.after_opening.is_none_or(|place| {
            place == self.place.at && self.place.after_word != Some(self.place.at)
        }) && !is_blank(self.peek(1))
            // A doubled mark before a space, punctuation or the mark of the markup
            // around it, as in `a == b`, is text: the second one would close at
            // once.
            && !(self.peek(1) == self.peek(0)
                && self.peek(2).is_none_or(|next| {
                    AFTER_MARKUP.contains(next) || self.innermost_mark() == Some(next)
                }))
    }

    /// Whether `mark`, the innermost open markup, closes here.
    fn closes(&self, mark: char) -> bool {
        self.peek(0) == Some(mark)
            && !self.is_after_space()
            && self.peek(1).is_none_or(|next| {
                let around = match self.place.open.as_slice() {
                    [.., around, _] => Some(*around),
                    _ => self.mark_around,
                };
                AFTER_MARKUP.contains(next) || around == Some(next)
            })
    }

    fn open(&mut self, mark: char) {
        // The markup around it can go on over one more line end after this, but
        // code changes nothing for that.
        if !matches!(mark, '=' | '~') {
            self.place.lines = 0;
        }
        self.place.open.push(mark);
        self.place.at += 1;
        self.place.after_opening = Some(self.place.at);
    }

    /// Whether something after the mark here could close it. A text can have many
    /// marks that nothing closes, and all of it is read to find that out.
    fn may_close(&mut self, mark: char) -> bool {
        if self.beyond.is_some_and(|(beyond, _)| beyond.is_line) {
            // The lines below can close it.
            return true;
        }
        let at = self.place.at;
        let key = (mark, self.chars.len());
        if let Some((from, closing, may_close)) = self.closings.get(&key)
            && (*from..*closing).contains(&at)
        {
            return *may_close;
        }
        let find = |chars: &[char], mut range: Range<usize>| {
            range.find(|index| {
                chars[*index] == mark
                    && chars.get(index + 1).is_none_or(|next| {
                        // The mark of the markup around can follow as well.
                        !next.is_alphanumeric() || next.is_whitespace()
                    })
            })
        };
        let mut end = self.chars.len();
        let mut closing = find(self.chars, at + 1..end);
        if closing.is_none()
            && let Some((beyond, start)) = self.beyond
        {
            // Code can take in the line below, and with it what follows there.
            let own_end = start + end;
            let below = beyond.chars[own_end..].iter().skip(1);
            let length = below.take_while(|ch| **ch != '\n').count() + 1;
            let below_end = beyond.chars.len().min(own_end + length) - start;
            closing = find(&beyond.chars[start..start + below_end], end..below_end);
            end = below_end;
        }
        let closing = closing.unwrap_or(end);
        self.spend((closing - at) / SCAN);
        let below = self.below.as_ref();
        let may_close = closing < end
            || !self.is_in_line_below() && below.is_some_and(|below| below.marks.contains(&mark));
        self.closings.insert(key, (at, closing, may_close));
        may_close
    }

    fn close(&mut self) {
        self.place.at += 1;
        self.place.after_word = Some(self.place.at);
        self.place.open.pop();
    }

    /// The search for `mark` at this point.
    fn search(&self, mark: char, around: Option<char>) -> Search {
        let place = &self.place;
        Search {
            at: place.at,
            end: self.chars.len(),
            mark,
            around,
            // Outside of markup nobody counts them.
            lines: if place.open.is_empty() {
                0
            } else {
                place.lines
            },
            in_single_quotes: place.in_single_quotes,
            after_opening: place.after_opening.map(|after| after == place.at),
            after_space: self.is_after_space(),
            after_word: place.after_word == Some(place.at),
            space_elsewhere: place.after_space.filter(|space| space.depth != self.depth),
            nesting: None,
        }
    }

    fn nesting(&self) -> (usize, usize, usize) {
        let place = &self.place;
        (place.open.len(), place.quotations, self.note_depth)
    }

    /// Whether a search came to this point before and found no end.
    fn failed_from(&mut self, search: &Search) -> bool {
        if self.failed.is_empty() {
            return false;
        }
        if self.failed.contains(search) {
            return true;
        }
        let nested = Search {
            nesting: Some(self.nesting()),
            ..search.clone()
        };
        let failed = self.failed.contains(&nested);
        self.too_deep |= failed;
        failed
    }

    /// Where a search that came to this point before found its end.
    fn closed_from(&mut self, search: &Search) -> Option<(Place, &'a [char])> {
        if let Some(end) = self.closed.get(search) {
            return Some(end.clone());
        }
        let nested = Search {
            nesting: Some(self.nesting()),
            ..search.clone()
        };
        let end = self.closed.get(&nested)?.clone();
        self.too_deep = true;
        Some(end)
    }

    /// Remember a search that found no end.
    fn fail(&mut self, points: Vec<Search>, nesting: (usize, usize, usize)) {
        let nesting = self.too_deep.then_some(nesting);
        let points = points.into_iter();
        self.failed
            .extend(points.map(|point| Search { nesting, ..point }));
    }

    /// Whether the markup here, which is nested too deeply to be read, would not
    /// close anyway. Markup from the end of the text up to here is tried by
    /// itself for that, so that each one finds the ones after it tried.
    fn fails_alone(&mut self, mark: char) -> bool {
        let at = self.place.at;
        let around = self.place.open.last().copied();
        let end = self.chars.len();
        let kind = (around, self.place.lines, self.place.in_single_quotes, end);
        let tried = self.tried_alone.get(&kind).copied().unwrap_or(end);
        if !self.is_trying_alone && at < tried {
            self.is_trying_alone = true;
            std::mem::swap(&mut self.closed, &mut self.closed_alone);
            let was_checking = std::mem::replace(&mut self.is_checking, true);
            self.tried_alone.insert(kind, at);
            self.spend((tried - at) / SCAN);
            let (place, chars) = (self.place.clone(), self.chars);
            let too_deep = self.too_deep;
            for from in (at..tried).rev() {
                let mark = chars[from];
                if self.is_exhausted() {
                    break;
                }
                let is_after_word = from > 0 && chars[from - 1].is_alphanumeric();
                if matches!(mark, '*' | '/' | '+' | '_') && !is_after_word {
                    self.place = Place {
                        at: from,
                        after_opening: Some(from),
                        open: around.into_iter().collect(),
                        lines: place.lines,
                        in_single_quotes: place.in_single_quotes,
                        ..Place::default()
                    };
                    self.emphasis(mark);
                    self.go_back(place.clone(), chars);
                }
            }
            self.place = place;
            self.too_deep = too_deep;
            self.is_trying_alone = false;
            std::mem::swap(&mut self.closed, &mut self.closed_alone);
            self.is_checking = was_checking;
        }
        let first = Search {
            at: at + 1,
            after_opening: Some(true),
            after_space: false,
            after_word: false,
            space_elsewhere: None,
            ..self.search(mark, around)
        };
        self.failed.contains(&first)
    }

    fn emphasis(&mut self, mark: char) -> Option<Inlines> {
        if !self.opens() {
            return None;
        }
        if self.place.open.len() >= MAX_DEPTH {
            self.too_deep |= !self.fails_alone(mark);
            return None;
        }
        // In a run of marks by itself the outer two enclose the others.
        let run = self.chars[self.place.at..]
            .iter()
            .take_while(|ch| **ch == mark)
            .count();
        let ends = self
            .peek(run)
            .is_none_or(|next| AFTER_MARKUP.contains(next));
        if run > 2 && ends {
            self.place.lines = 0;
            self.place.at += run;
            self.place.after_word = Some(self.place.at);
            let inner = vec![Inline::Str(mark.to_string().repeat(run - 2))];
            return Some(marked_up(mark, inner));
        }
        if !self.may_close(mark) {
            return None;
        }
        if !self.is_checking {
            // Markup that does not close can have much in it that does. That is
            // not read before it is known to be of use.
            let (place, chars) = (self.place.clone(), self.chars);
            let too_deep = self.too_deep;
            self.is_checking = true;
            let markup = self.emphasis(mark);
            self.is_checking = false;
            markup?;
            self.go_back(place, chars);
            self.too_deep = too_deep;
        }
        let around = self.place.open.last().copied();
        self.open(mark);
        let nesting = self.nesting();
        let was_too_deep = std::mem::take(&mut self.too_deep);
        let mut points = Vec::new();
        let mut content = Inlines::default();
        let is_closed = loop {
            let point = self.search(mark, around);
            if self.failed_from(&point) {
                break false;
            }
            if self.is_checking
                && let Some((end, chars)) = self.closed_from(&point)
            {
                // What is in it does not matter here.
                self.place.at = end.at;
                self.place.lines = end.lines;
                self.place.after_opening = end.after_opening;
                self.place.after_space = end.after_space;
                self.set_chars(chars);
                break true;
            }
            points.push(point);
            match self.object() {
                Some(object) => content.append(object),
                None => break false,
            }
            if self.closes(mark) {
                break true;
            }
        };
        if !is_closed {
            self.fail(points, nesting);
        } else if self.is_checking {
            let nesting = self.too_deep.then_some(nesting);
            let end = Place {
                open: Vec::new(),
                ..self.place.clone()
            };
            let points = points.into_iter();
            let found = |point| (Search { nesting, ..point }, (end.clone(), self.chars));
            self.closed.extend(points.map(found));
        }
        self.too_deep |= was_too_deep;
        if !is_closed {
            return None;
        }
        self.close();
        Some(marked_up(mark, content.trimmed().0))
    }

    fn verbatim(&mut self, mark: char) -> Option<Inlines> {
        if !self.opens() {
            return None;
        }
        let start = self.place.at;
        let around = self.place.open.last().copied();
        let key = (mark, around, self.chars.len());
        let known = self.code_ends.get(&key);
        if let Some(known) = known.filter(|known| known.starts.contains(&start)).cloned() {
            let (end, chars) = known.end?;
            if self.is_checking {
                return Some(self.known_code(end, chars));
            }
        }
        self.open(mark);
        let mut content = String::new();
        let mut line_end = None;
        loop {
            if line_end.is_none() {
                match self.peek(0) {
                    None => self.take_line_with(mark),
                    Some('\n') if self.place.at + 1 == self.chars.len() => {
                        self.take_line_for_code(mark, around);
                    }
                    _ => {}
                }
            }
            // Code that starts further on in this line was read before, and what
            // it looked through from its second character on does not close it.
            if line_end.is_none()
                && self.place.at > start + 2
                && let Some(known) = self.code_ends.get_mut(&key)
                && known.starts.contains(&(self.place.at - 2))
                && (known.end.is_none() || self.is_checking)
            {
                known.starts.start = start;
                let end = known.end;
                self.place.open.pop();
                let (end, chars) = end?;
                return Some(self.known_code(end, chars));
            }
            let ch = self.peek(0);
            if ch.is_none() || ch == Some('\n') && line_end.is_some() {
                self.place.open.pop();
                // Only the line that it starts in was searched for other code.
                let starts = start..line_end.unwrap_or(self.chars.len());
                self.code_ends.insert(key, CodeEnd { starts, end: None });
                return None;
            }
            let ch = ch?;
            self.place.at += 1;
            if ch == '\n' {
                line_end = Some(self.place.at);
                self.note_space();
                content.push(' ');
            } else {
                self.note_character(ch);
                content.push(ch);
            }
            if self.closes(mark) {
                break;
            }
            self.spend(usize::from(self.place.at.is_multiple_of(SCAN)));
        }
        if let Some(line_end) = line_end {
            let starts = start..line_end - 1;
            let end = Some((self.place.at, self.chars));
            self.code_ends.insert(key, CodeEnd { starts, end });
        }
        self.close();
        let classes: &[&str] = if mark == '=' { &["verbatim"] } else { &[] };
        Some(Inlines::one(Inline::Code(attr(classes), content)))
    }

    /// Code of which only the end matters, with its closing mark at `end`.
    fn known_code(&mut self, end: usize, chars: &'a [char]) -> Inlines {
        self.set_chars(chars);
        self.place.at = end + 1;
        self.place.after_word = Some(self.place.at);
        Inlines::one(Inline::Code(Attr::empty(), String::new()))
    }

    fn script(&mut self, mark: char) -> Option<Inlines> {
        if !self.extensions.scripts || self.place.after_word != Some(self.place.at) {
            return None;
        }
        let start = self.place.at + 1;
        let next = self.chars.get(start).copied()?;
        let (content, end) =
            if matches!(next, '{' | '(') && (next == '{' || !self.extensions.braced_scripts_only) {
                let close = if next == '{' { '}' } else { ')' };
                let mut level = 0_usize;
                let mut length = 0;
                loop {
                    let ch = self.chars.get(start + length).copied()?;
                    length += 1;
                    self.spend(usize::from(length % SCAN == 0));
                    if ch == '\n' {
                        return None;
                    } else if ch == next {
                        level += 1;
                    } else if ch == close {
                        level -= 1;
                        if level == 0 {
                            break;
                        }
                    }
                }
                let braces = usize::from(next == '{');
                let from = start + braces;
                let content = self.slice(from, start + length - braces);
                (self.nested(&content, Some(from)).0, start + length)
            } else if self.extensions.braced_scripts_only {
                return None;
            } else if next == '*' {
                (vec![Inline::Str("*".to_owned())], start + 1)
            } else {
                let sign = usize::from(matches!(next, '+' | '-'));
                let letters = self.chars[start + sign..]
                    .iter()
                    .take_while(|ch| ch.is_alphanumeric())
                    .count();
                if letters == 0 {
                    return None;
                }
                let end = start + sign + letters;
                (vec![Inline::Str(self.slice(start, end))], end)
            };
        self.place.at = end;
        Some(Inlines::one(if mark == '_' {
            Inline::Subscript(content)
        } else {
            Inline::Superscript(content)
        }))
    }

    fn note(&mut self) -> Option<Inlines> {
        if !self.starts("[fn:") {
            let digits = self.chars[self.place.at + 1..]
                .iter()
                .take_while(|ch| ch.is_ascii_digit())
                .count();
            let end = self.place.at + 1 + digits;
            if digits == 0 || self.chars.get(end) != Some(&']') {
                return None;
            }
            let label = self.slice(self.place.at + 1, end);
            let note = self.defined_note(label);
            self.place.at = end + 1;
            return Some(Inlines::one(note));
        }
        let start = self.place.clone();
        let chars = self.chars;
        let note = match self.inline_note() {
            Some(note) => note,
            None => {
                self.go_back(start, chars);
                let from = self.place.at + 1;
                let is_end = |ch: &char| *ch == ']' || is_space(*ch);
                let end = from + self.chars[from..].iter().position(is_end)?;
                self.spend((end - from) / SCAN);
                if self.chars[end] != ']' || end == from + 3 {
                    return None;
                }
                self.place.at = end + 1;
                self.defined_note(self.slice(from, end))
            }
        };
        let is_shown = self.extensions.notes || matches!(note, Inline::Str(_));
        Some(if is_shown {
            Inlines::one(note)
        } else {
            Inlines::default()
        })
    }

    /// `[fn:label:text]` with or without a label.
    fn inline_note(&mut self) -> Option<Inline> {
        let label = self.chars[self.place.at + 4..]
            .iter()
            .take_while(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
            .count();
        let text = self.place.at + 5 + label;
        let is_empty = self.chars.get(text) == Some(&']');
        if self.chars.get(text - 1) != Some(&':') || is_empty {
            return None;
        }
        if !self.has_bracket(text) {
            return None;
        }
        if self.note_depth >= MAX_DEPTH {
            self.too_deep = true;
            return None;
        }
        self.place.at = text;
        self.note_depth += 1;
        let contents = self.note_text();
        self.note_depth -= 1;
        let contents = contents?;
        self.place.at += 1;
        Some(Inline::Note(vec![Block::Para(contents.trimmed().0)]))
    }

    /// The note with this label, or its place if it is put in later. Without
    /// a note the reference is text.
    fn defined_note(&self, label: String) -> Inline {
        if let Some(labels) = self.notes.later {
            if labels.contains(&label) {
                let place = Attr {
                    identifier: label,
                    ..attr(&[super::blocks::NAMED_NOTE])
                };
                return Inline::Span(place, Vec::new());
            }
        } else if let Some(contents) = self.notes.definitions.get(&label) {
            if self.is_checking {
                return Inline::Note(Vec::new());
            }
            if let Some(contents) = repetition::copy(contents) {
                return Inline::Note(contents);
            }
        }
        Inline::Str(format!("[{label}]"))
    }

    /// Whether a closing bracket comes at all after this place, which can be in the
    /// lines below.
    fn has_bracket(&mut self, from: usize) -> bool {
        if let Some((beyond, start)) = self.beyond {
            // This knows the places in all of the text. To search the text again each
            // time that it takes in more would take quadratic time.
            let last = beyond.ends.get("]").and_then(|places| places.last());
            return last.is_some_and(|last| *last >= start + from);
        }
        let is_below = |below: &Below<'_>| below.marks.contains(&']');
        if self.below.as_ref().is_some_and(is_below) {
            return true;
        }
        let chars = self.chars;
        let last = self.last_brackets.entry(chars.len());
        let last = last.or_insert_with(|| chars.iter().rposition(|ch| *ch == ']'));
        last.is_some_and(|last| last >= from)
    }

    fn note_text(&mut self) -> Option<Inlines> {
        let nesting = self.nesting();
        let was_too_deep = std::mem::take(&mut self.too_deep);
        let mut points = Vec::new();
        let mut contents = Inlines::default();
        let is_closed = loop {
            if self.peek(0) == Some(']') {
                break true;
            }
            // Many notes can start in a text without an end for any of them.
            let point = self.search(']', self.innermost_mark());
            if self.failed_from(&point) {
                break false;
            }
            points.push(point);
            match self.object() {
                Some(object) => contents.append(object),
                None => break false,
            }
            if self.is_exhausted() {
                return None;
            }
        };
        if !is_closed {
            self.fail(points, nesting);
        }
        self.too_deep |= was_too_deep;
        is_closed.then_some(contents)
    }

    /// Citations keep their source text until a citation processor runs.
    fn citation(&mut self) -> Option<Inlines> {
        if !self.extensions.citations || self.depth >= MAX_DEPTH {
            return None;
        }
        if !self.starts("[cite:") && !self.starts("[cite/") {
            return None;
        }
        let close = self.citation_end()?;
        let source = self.slice(self.place.at, close + 1);
        let citations = if self.is_checking {
            let mut affixes = Vec::new();
            let citations = citations(&source, |text| {
                affixes.push(text.to_owned());
                Inlines::default()
            })?;
            let affixes: Vec<&str> = affixes.iter().map(String::as_str).collect();
            self.check_parts(&affixes, None, true);
            citations
        } else {
            citations(&source, |text| self.part(text, None, true))?
        };
        let cite = Inline::Cite(citations, text(&source).0);
        self.place.at = close + 1;
        self.place.after_opening = None;
        Some(Inlines::one(cite))
    }

    /// The bracket that closes the citation here, also below this text.
    fn citation_end(&mut self) -> Option<usize> {
        let at = self.place.at;
        if let Some(close) = self.closing_bracket(at) {
            return Some(close);
        }
        let (beyond, start) = self.beyond?;
        let close = *beyond.citation_ends.get(&(start + at))?;
        if self.is_exhausted() || close >= beyond.chars.len() {
            return None;
        }
        self.go_on_to(close);
        Some(close - start)
    }

    /// The bracket that closes the one at `from`.
    fn closing_bracket(&self, from: usize) -> Option<usize> {
        let mut level = 0_usize;
        let length = self.chars[from..].iter().position(|ch| {
            match ch {
                '[' => level += 1,
                ']' => level = level.saturating_sub(1),
                _ => {}
            }
            level == 0
        });
        self.spend(length.unwrap_or(self.chars.len() - from) / SCAN);
        length.map(|length| from + length)
    }

    fn bare_citation(&mut self) -> Option<Inlines> {
        if !self.extensions.citations
            || !["cite:", "citep:", "citet:"]
                .iter()
                .any(|command| self.starts(command))
        {
            return None;
        }
        let length = self.chars[self.place.at..]
            .iter()
            .position(|ch| *ch == ':')?;
        let mode = if self.starts("citep:") {
            CitationMode::NormalCitation
        } else {
            CitationMode::AuthorInText
        };
        let is_mark = |ch: char| "-_:\\./".contains(ch);
        let mut citations = Vec::new();
        let mut end = self.place.at + length;
        // A colon or a comma comes before each key.
        while citations.is_empty() || self.chars.get(end) == Some(&',') {
            let from = end + 1 + usize::from(self.chars.get(end + 1) == Some(&'&'));
            let key: String = self.chars[from.min(self.chars.len())..]
                .iter()
                .take_while(|ch| ch.is_alphanumeric() || is_mark(**ch))
                .collect();
            let key = key.trim_end_matches(is_mark);
            if key.is_empty() {
                break;
            }
            let key_end = from + key.chars().count();
            // In a part that is read by itself, Pandoc finds no end of a key that has
            // only marks after it.
            let goes_on = || self.chars[key_end..].iter().any(|ch| !is_mark(*ch));
            if self.is_part && !goes_on() {
                break;
            }
            citations.push(citation_for(key, mode));
            end = key_end;
        }
        if citations.is_empty() {
            return None;
        }
        let source = self.slice(self.place.at, end);
        self.place.at = end;
        Some(Inlines::one(Inline::Cite(citations, text(&source).0)))
    }

    /// The text of a link target or label up to its closing bracket. A label
    /// may go on in a second line.
    fn bracketed(&self, from: usize, is_label: bool) -> Option<usize> {
        let mut line = from;
        let mut lines = 1;
        for (index, ch) in self.chars.iter().enumerate().skip(from) {
            match ch {
                ']' => {
                    self.spend((index - from) / SCAN);
                    return (index > line || lines == 1).then_some(index);
                }
                '[' if !is_label => return None,
                '\n' if is_label && lines == 1 => {
                    lines = 2;
                    line = index + 1;
                }
                '\n' => return None,
                _ => {}
            }
        }
        self.spend((self.chars.len() - from) / SCAN);
        None
    }

    /// The closing bracket of a label that starts with one at `from`. Such a label
    /// takes in all of its line, also other brackets, and ends in the next one.
    fn end_of_bracket_label(&mut self, from: usize) -> Option<usize> {
        let text_end = self.chars.len();
        if let Some((starts, close)) = self.bracket_labels.get(&text_end)
            && starts.contains(&from)
        {
            let close = *close;
            if close.is_some_and(|close| close >= text_end) {
                self.take_line_with(']');
            }
            return close;
        }
        let line_end = self.chars[from..].iter().position(|ch| *ch == '\n');
        let line_end = line_end.map_or(text_end, |length| from + length);
        self.spend((line_end - from) / SCAN);
        if line_end == text_end {
            self.take_line_with(']');
        }
        let below = self.chars.get(line_end + 1..).unwrap_or_default();
        let length = below.iter().position(|ch| matches!(ch, ']' | '\n'));
        self.spend(length.unwrap_or(below.len()) / SCAN);
        let close = length
            .filter(|length| *length > 0 && below[*length..].starts_with(&[']', ']']))
            .map(|length| line_end + 1 + length);
        self.bracket_labels
            .insert(text_end, (from..line_end, close));
        close
    }

    fn link(&mut self) -> Option<Inlines> {
        if !self.starts("[[") {
            return None;
        }
        let start = self.place.at + 2;
        let close = self.bracketed(start, false)?;
        let target = self.slice(start, close);
        let after = close + 1;
        let link = match self.chars.get(after)? {
            ']' if close > start => {
                self.place.at = after + 1;
                plain_target(&target)
            }
            '[' => {
                let end = if self.chars.get(after + 1) == Some(&']') {
                    self.end_of_bracket_label(after + 1)?
                } else {
                    // Each link looks only as far as the first of them.
                    let mut label = self.chars[after + 1..].iter();
                    if !label.any(|ch| matches!(ch, '\n' | ']')) {
                        self.take_line_with(']');
                    }
                    self.bracketed(after + 1, true)?
                };
                if self.chars.get(end + 1) != Some(&']') {
                    return None;
                }
                let label = self.slice(after + 1, end).replace('\n', " ");
                let target = self.expanded_target(&target);
                self.place.at = end + 2;
                self.place.after_opening = None;
                let image = label
                    .strip_prefix("file:")
                    .or_else(|| label.contains("://").then_some(label.as_str()))
                    .filter(|path| is_image(path) && !path.contains(is_space));
                match image {
                    Some(path) => Inline::Link(
                        Attr::empty(),
                        vec![image_of(path.to_owned())],
                        Target {
                            url: target,
                            title: String::new(),
                        },
                    ),
                    None => link_to(&target, self.nested(&label, Some(after + 1)).0),
                }
            }
            _ => return None,
        };
        Some(Inlines::one(link))
    }

    /// Replace a `#+LINK` abbreviation before the first colon.
    fn expanded_target(&self, target: &str) -> String {
        let Some((name, rest)) = target.split_once(':') else {
            return target.to_owned();
        };
        match self.notes.links.get(name) {
            Some(format) if format.contains("%s") => format.replace("%s", rest),
            Some(format) if format.contains("%h") => {
                format.replace("%h", &crate::rst::escape_uri(rest))
            }
            Some(format) => format!("{format}{rest}"),
            None => target.to_owned(),
        }
    }

    fn target(&mut self) -> Option<Inlines> {
        if !self.starts("<<") {
            return None;
        }
        let start = self.place.at + 2;
        let length = self.chars[start..]
            .iter()
            .take_while(|ch| !is_space(**ch) && !"<>\"'".contains(**ch))
            .count();
        let end = start + length;
        if length == 0 || !self.chars[end..].starts_with(&['>', '>']) {
            return None;
        }
        let identifier = anchor_name(&self.slice(start, end));
        self.place.at = end + 2;
        while self.peek(0) == Some(' ') {
            self.place.at += 1;
            self.place.after_opening = Some(self.place.at);
        }
        Some(Inlines::one(Inline::Span(
            Attr {
                identifier,
                ..Attr::empty()
            },
            Vec::new(),
        )))
    }

    fn angle_link(&mut self) -> Option<Inlines> {
        let start = self.place.at + 1;
        let length = self.chars[start..]
            .iter()
            .take_while(|ch| !is_space(**ch) && !"<>".contains(**ch))
            .count();
        self.spend(length / SCAN);
        let source = self.slice(start, start + length);
        if self.chars.get(start + length) != Some(&'>') || !is_uri(&source) {
            return None;
        }
        self.place.at = start + length + 1;
        Some(Inlines::one(address(&source)))
    }

    fn plain_link(&mut self) -> Option<Inlines> {
        let scheme = self.chars[self.place.at..]
            .iter()
            .take(32)
            .position(|ch| *ch == ':')?;
        if scheme == 0 {
            return None;
        }
        let (text, url, end) = crate::dokuwiki::uri::uri(self.chars, self.place.at)?;
        self.place.at = end;
        Some(Inlines::one(Inline::Link(
            Attr::empty(),
            vec![Inline::Str(text)],
            Target {
                url,
                title: String::new(),
            },
        )))
    }

    /// `{{{name(argument,argument)}}}`
    fn macro_call(&mut self) -> Option<Inlines> {
        if !self.starts("{{{") || self.depth >= MAX_MACRO_DEPTH {
            return None;
        }
        let start = self.place.at + 3;
        let end = self.find(start, "}}}")?;
        let call = self.slice(start, end);
        let (name, arguments) = match call.split_once('(') {
            Some((name, arguments)) => (name, arguments.strip_suffix(')')?),
            None => (call.as_str(), ""),
        };
        let definition = self.notes.macros.get(&name.to_lowercase())?;
        let arguments: Vec<&str> = arguments.split(',').map(str::trim).collect();
        let mut expansion = String::new();
        let mut rest = definition.as_str();
        while let Some((before, after)) = rest.split_once('$') {
            expansion.push_str(before);
            match after.chars().next().and_then(|ch| ch.to_digit(10)) {
                Some(number) => {
                    let argument = (number as usize)
                        .checked_sub(1)
                        .and_then(|index| arguments.get(index));
                    expansion.push_str(argument.copied().unwrap_or_default());
                    rest = &after[1..];
                }
                None => {
                    expansion.push('$');
                    rest = after;
                }
            }
        }
        expansion.push_str(rest);
        self.spend(expansion.len());
        if self.is_exhausted() {
            return None;
        }
        self.place.at = end + 3;
        Some(self.nested(&expansion, None))
    }

    fn command(&mut self) -> Option<Inlines> {
        if self.starts("\\\\") {
            let spaces = self.chars[self.place.at + 2..]
                .iter()
                .take_while(|ch| is_space(**ch) && **ch != '\n')
                .count();
            let end = self.place.at + 2 + spaces;
            if end == self.chars.len() {
                self.take_line_below(true);
            }
            if self.chars.get(end) == Some(&'\n') {
                self.place.at = end + 1;
                self.place.after_opening = Some(self.place.at);
                self.note_space();
                return Some(Inlines::one(Inline::LineBreak));
            }
        }
        for (open, close, kind) in [
            ("\\(", "\\)", MathType::InlineMath),
            ("\\[", "\\]", MathType::DisplayMath),
        ] {
            if self.starts(open)
                && let Some(end) = self.find_end(self.place.at + 2, close)
            {
                let found = Inline::Math(kind, self.slice(self.place.at + 2, end));
                self.place.at = end + 2;
                return Some(Inlines::one(found));
            }
        }
        if self.starts("\\-") && self.extensions.special_strings() {
            self.place.at += 2;
            self.place.after_opening = Some(self.place.at);
            let found = Inline::Str("\u{ad}".to_owned());
            return Some(Inlines::one(found));
        }
        if self.starts("\\begin{")
            && let Some(name_end) = self.find(self.place.at, "}")
        {
            let name = self.slice(self.place.at + 7, name_end);
            let closing = format!("\\end{{{name}}}");
            if crate::texmath::is_math_environment(&name)
                && let Some(end) = self.find_end(name_end, &closing)
            {
                let end = end + closing.chars().count();
                let found = Inline::RawInline("latex".into(), self.slice(self.place.at, end));
                self.place.at = end;
                return Some(Inlines::one(found));
            }
        }
        if !self.extensions.entities {
            return None;
        }
        // The end of an environment was looked for above.
        if self.starts("\\begin{") || !self.peek(1).is_some_and(char::is_alphabetic) {
            return None;
        }
        self.take_arguments();
        let mut source = self.command_source();
        if self.take_argument_below(source.as_deref()) {
            source = self.command_source();
        }
        let mut source = source?;
        self.place.at += source.chars().count();
        // The whole command can name an entity, as `\frac12` does.
        let entity_name = source[1..].trim_end_matches("{}");
        // Empty braces after a symbol that is no named entity count in the formula.
        let found = if source.ends_with("{}") {
            named_entity(entity_name)
        } else {
            entity(entity_name)
        };
        if let Some(text) = found {
            return Some(Inlines::one(Inline::Str(text)));
        }
        if matches!(entity_name, "LaTeX" | "TeX") {
            let found = Inline::RawInline("latex".into(), format!("\\{entity_name}"));
            return Some(Inlines::one(found));
        }
        // They only end the name of a command that takes no argument.
        if crate::md::parser::tex::stands_alone(entity_name) {
            source.truncate(1 + entity_name.len());
        }
        // Otherwise Pandoc tries it as math first.
        let mut found = Inlines::default();
        match crate::texmath::tex_to_inlines(&source) {
            Ok(inlines) => found.append(Inlines(inlines)),
            Err(_) => found.append(Inlines::one(Inline::RawInline("latex".into(), source))),
        }
        Some(found)
    }

    fn dollar_math(&mut self) -> Option<Inlines> {
        let start = self.place.at;
        if self.starts("$$") {
            let end = self.find_end(start + 2, "$$")?;
            self.place.at = end + 2;
            let source = self.slice(start + 2, end);
            return Some(Inlines::one(Inline::Math(MathType::DisplayMath, source)));
        }
        if is_blank(self.peek(1)) || self.peek(1).is_some_and(|ch| ".,;$".contains(ch)) {
            return None;
        }
        let end = self.find_end(start + 1, "$")?;
        let last = self.chars[end - 1];
        let after = self.chars.get(end + 1).copied();
        let source = self.slice(start + 1, end);
        if is_space(last)
            || ".,;".contains(last)
            || after.is_some_and(|ch| !AFTER_MATH.contains(ch))
            || source.matches('\n').count() > 2
        {
            return None;
        }
        self.place.at = end + 1;
        Some(Inlines::one(Inline::Math(MathType::InlineMath, source)))
    }

    fn export_snippet(&mut self) -> Option<Inlines> {
        if !self.starts("@@") {
            return None;
        }
        let end = self.find_end(self.place.at + 2, "@@")?;
        let source = self.slice(self.place.at + 2, end);
        let (format, contents) = source.split_once(':')?;
        let is_name = |ch: char| ch.is_alphanumeric() || matches!(ch, '-' | '_');
        if format.is_empty() || !format.chars().all(is_name) {
            return None;
        }
        self.place.at = end + 2;
        Some(Inlines::one(Inline::RawInline(
            format.to_owned(),
            contents.to_owned(),
        )))
    }

    /// A quotation ends at the next quotation mark between objects, a single
    /// one only before something else than a letter. Without an end, a double
    /// mark still opens, and takes in the rest of the text.
    fn quotation(&mut self, mark: char) -> Option<Inlines> {
        let is_single = mark == '\'';
        if self.place.after_word == Some(self.place.at)
            || is_blank(self.peek(1))
            || is_single && (self.place.in_single_quotes || !self.may_close(mark))
        {
            return None;
        }
        if self.place.quotations >= MAX_DEPTH {
            self.too_deep = true;
            return None;
        }
        // The second of two apostrophes can start one, the first cannot unless a
        // letter follows.
        if is_single
            && self.peek(1) == Some(mark)
            && !self.peek(2).is_some_and(char::is_alphanumeric)
        {
            return None;
        }
        let around = self.place.clone();
        self.place.quotations += 1;
        self.place.in_single_quotes |= is_single;
        self.place.at += 1;
        self.place.after_opening = Some(self.place.at);
        let nesting = self.nesting();
        let was_too_deep = std::mem::take(&mut self.too_deep);
        let mut points = Vec::new();
        let mut contents = Inlines::default();
        let mut is_empty = true;
        let is_closed = loop {
            let closes = if is_single {
                !is_empty && !self.peek(1).is_some_and(char::is_alphanumeric)
            } else {
                true
            };
            if closes && self.peek(0) == Some(mark) {
                break true;
            }
            if is_single && !is_empty {
                let point = self.search(mark, self.place.open.last().copied());
                if self.failed_from(&point) {
                    break false;
                }
                points.push(point);
            }
            match self.object() {
                Some(object) => contents.append(object),
                None => break false,
            }
            is_empty = false;
        };
        if !is_closed {
            self.fail(points, nesting);
        }
        self.too_deep |= was_too_deep;
        self.place.quotations = around.quotations;
        self.place.in_single_quotes = around.in_single_quotes;
        if self.is_exhausted() {
            return None;
        }
        if is_closed {
            self.place.at += 1;
            let kind = if is_single {
                self.place.after_opening = Some(self.place.at);
                QuoteType::SingleQuote
            } else {
                self.note_space();
                QuoteType::DoubleQuote
            };
            return Some(Inlines::one(Inline::Quoted(kind, contents.trimmed().0)));
        }
        if is_single {
            return None;
        }
        let mut opened = Inlines::str('“');
        opened.append(contents);
        Some(opened)
    }

    fn source(&mut self) -> Option<Inlines> {
        if !self.starts("src_") {
            return None;
        }
        let start = self.place.at + 4;
        let length = self.chars[start..]
            .iter()
            .take_while(|ch| ch.is_alphanumeric() || **ch == '-')
            .count();
        let mut open = start + length;
        let mut settings = String::new();
        if self.chars.get(open) == Some(&'[') {
            let close = self.find(open, "]")?;
            settings = self.slice(open + 1, close);
            open = close + 1;
        }
        if length == 0 || self.chars.get(open) != Some(&'{') {
            return None;
        }
        let close = self.find(open, "}")?;
        if self.chars[start..close].contains(&'\n') {
            return None;
        }
        let code = self.slice(open + 1, close);
        self.place.at = close + 1;
        if settings.contains(":exports none") || settings.contains(":exports results") {
            return Some(Inlines::default());
        }
        let language = self.slice(start, start + length);
        let attr = super::blocks::source_attr(&language, &settings);
        Some(Inlines::one(Inline::Code(attr, code)))
    }
}

fn marked_up(mark: char, content: Vec<Inline>) -> Inlines {
    Inlines::one(match mark {
        '*' => Inline::Strong(content),
        '/' => Inline::Emph(content),
        '_' => Inline::Underline(content),
        _ => Inline::Strikeout(content),
    })
}

/// The marks that open and close markup, code and single quotations.
const MARKS: &str = "*/+_=~'";

/// Characters that may come after closing markup.
const AFTER_MARKUP: &str = "-\t\n !\"'),.:;?}[\u{200b}";

/// Characters that may come after the closing dollar sign of a formula.
const AFTER_MATH: &str = "-\t\n \"'),.:;?";

/// Characters that end a word. Everything else is plain text.
fn is_special(ch: char) -> bool {
    "\"$'()*+-,./:;<=>@[\\]^_{|}~\u{200b}".contains(ch)
}

/// An anchor's name with everything an identifier cannot hold replaced.
fn anchor_name(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch.is_alphanumeric() || "_.-:".contains(ch) {
                ch
            } else {
                '-'
            }
        })
        .collect()
}

fn citation_for(key: &str, mode: CitationMode) -> Citation {
    Citation {
        id: key.trim().to_owned(),
        mode,
        prefix: Vec::new(),
        suffix: Vec::new(),
        note_number: 0,
        hash: 0,
    }
}

/// Whether this can stand around the key of a citation: its brackets are closed in
/// it, and it has no superscript.
fn is_affix(text: &str) -> bool {
    let mut level = 0_usize;
    for ch in text.chars() {
        match ch {
            '^' => return false,
            '[' => level += 1,
            ']' if level == 0 => return false,
            ']' => level -= 1,
            _ => {}
        }
    }
    level == 0
}

/// The citations in `source`, with the text around their keys read by `affix`.
fn citations(source: &str, mut affix: impl FnMut(&str) -> Inlines) -> Option<Vec<Citation>> {
    let (style, rest) = source
        .strip_prefix("[cite")?
        .strip_suffix(']')?
        .split_once(':')?;
    let mode = match style {
        "/t" | "/text" => CitationMode::AuthorInText,
        "/na" | "/noauthor" => CitationMode::SuppressAuthor,
        _ => CitationMode::NormalCitation,
    };
    if style.trim_start_matches('/').contains('/') {
        return None;
    }
    let start = rest.len() - rest.trim_start_matches(is_space).len();
    if rest[..start].matches('\n').count() > 1 {
        return None;
    }
    let ends_key = |ch: char| !ch.is_alphanumeric() && !"-.:?!`'/*@+|(){}<>&_^$#%~".contains(ch);
    let parts: Vec<(&str, Option<&str>)> = rest
        .split(';')
        .map(|part| match part.split_once('@') {
            Some((prefix, key)) if is_affix(prefix) => (prefix, Some(key)),
            _ => (part, None),
        })
        .collect();
    // Text without a key belongs to all citations, before or after them.
    let last = parts.len() - 1;
    let is_valid = parts
        .iter()
        .enumerate()
        .all(|(index, (text, key))| match key {
            Some(key) => {
                let end = key.find(ends_key).unwrap_or(key.len());
                end > 0 && is_affix(&key[end..])
            }
            None => (index == 0 || index == last) && is_affix(text),
        });
    if !is_valid || parts.iter().all(|(_, key)| key.is_none()) {
        return None;
    }
    let mut result: Vec<Citation> = Vec::new();
    let mut common_prefix = Vec::new();
    for (index, (mut prefix, key)) in parts.into_iter().enumerate() {
        if index == 0 {
            prefix = prefix.trim_start_matches(is_space);
        }
        let Some(key) = key else {
            match result.last_mut() {
                Some(last) => last.suffix.extend(affix(prefix).0),
                None => common_prefix = affix(prefix).trimmed().0,
            }
            continue;
        };
        let end = key.find(ends_key).unwrap_or(key.len());
        let (key, suffix) = key.split_at(end);
        let mode = if !result.is_empty() && mode == CitationMode::AuthorInText {
            CitationMode::NormalCitation
        } else {
            mode
        };
        let mut citation = citation_for(key, mode);
        citation.prefix = std::mem::take(&mut common_prefix);
        citation.prefix.extend(affix(prefix).trimmed().0);
        citation.suffix = affix(suffix).0;
        if mode == CitationMode::AuthorInText && citation.suffix.first() == Some(&Inline::Space) {
            citation.suffix.remove(0);
        }
        result.push(citation);
    }
    Some(result)
}

/// The Unicode text of an Org entity.
fn named_entity(name: &str) -> Option<String> {
    if !name.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        return None;
    }
    let special = match name {
        "nbsp" => "\u{a0}",
        "ndash" => "–",
        "mdash" => "—",
        "dots" | "hellip" => "…",
        "shy" => "\u{ad}",
        "epsilon" => "ϵ",
        "varepsilon" => "ε",
        // Accents stand on a space.
        "DotDot" => " \u{20dc}",
        "DownBreve" => " \u{311}",
        "TripleDot" | "tdot" => " \u{20db}",
        _ => "",
    };
    if !special.is_empty() {
        return Some(special.to_owned());
    }
    crate::common::decode_named_entity(name)
}

/// The same, or that of a TeX symbol.
fn entity(name: &str) -> Option<String> {
    if let Some(text) = named_entity(name) {
        return Some(text);
    }
    // Anything after a symbol is a part of the formula.
    if !name.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return None;
    }
    let inlines = crate::texmath::tex_to_inlines(&format!("\\{name}")).ok()?;
    let text = stringify(&inlines);
    let trimmed = text.trim();
    (!trimmed.is_empty() && trimmed != name && !trimmed.contains('\\')).then(|| trimmed.to_owned())
}

fn is_image(path: &str) -> bool {
    let extension = path.rsplit_once('.').map(|(_, extension)| extension);
    extension.is_some_and(|extension| {
        matches!(
            extension.to_ascii_lowercase().as_str(),
            "jpeg" | "jpg" | "png" | "gif" | "svg" | "webp"
        )
    })
}

/// The address a link target stands for, unless it names something inside
/// the document.
fn link_path(target: &str) -> Option<String> {
    if let Some(path) = target.strip_prefix("file:") {
        return Some(if path.starts_with('/') && !path.starts_with("//") {
            format!("file://{path}")
        } else {
            path.to_owned()
        });
    }
    if target.starts_with('/') {
        return Some(format!("file://{target}"));
    }
    let relative = target.starts_with("./") || target.starts_with("../");
    let has_scheme = target.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "+-.".contains(ch))
    });
    (relative || has_scheme || target.starts_with('#')).then(|| target.to_owned())
}

fn image_of(path: String) -> Inline {
    Inline::Image(
        Attr::empty(),
        Vec::new(),
        Target {
            url: path,
            title: String::new(),
        },
    )
}

fn address(source: &str) -> Inline {
    Inline::Link(
        Attr::empty(),
        vec![Inline::Str(source.to_owned())],
        Target {
            url: source.to_owned(),
            title: String::new(),
        },
    )
}

fn plain_target(target: &str) -> Inline {
    match link_path(target) {
        Some(path) if is_image(&path) => image_of(path),
        _ => link_to(target, vec![Inline::Str(target.to_owned())]),
    }
}

/// Links to names are resolved once every anchor of the document is known.
fn link_to(target: &str, label: Vec<Inline>) -> Inline {
    let (attr, url) = match link_path(target) {
        Some(url) => (Attr::empty(), url),
        None if target.is_empty() => (Attr::empty(), String::new()),
        None => (attr(&[super::blocks::NAMED_LINK]), target.to_owned()),
    };
    Inline::Link(
        attr,
        label,
        Target {
            url,
            title: String::new(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_that_the_line_below_may_end_takes_linear_time() {
        for (unit, end) in [
            ("_=a ", "="),
            ("_=a ", ""),
            ("_=a_ ", "="),
            ("*_=a_* ", "="),
            ("*_=a_*\n", "="),
            ("*_=a ~b_* ", "="),
            ("*/_=a ~b ", "="),
            ("*/_=a ~b ", ""),
            ("'*_=a_* \"b ", "="),
            ("*[fn:: =a /b/ c] d* ", "=*x"),
            ("b=_\"_+\" ", "="),
            ("*\"=a /b/ c\" d* ", "=*x"),
            ("/*_=a b/ ", "=_*"),
            ("+/*_=a ", "=_*/ x"),
            ("+/*_=a ", "=_*/+ x"),
            ("'*_=a ", "=_*'"),
            ("\"*_=a ", "=_*\""),
            ("*_=a [fn:: b] ", "=_*"),
            ("*_=a \\foo ", "=_"),
            ("***a ", ""),
            ("*=a {{{b ", "=*x"),
        ] {
            let limit = std::time::Duration::from_secs(10);
            crate::linear_time::assert_linear(unit, 4_000, limit, |size| {
                let steps = Cell::new(usize::MAX);
                let notes = Notes {
                    definitions: &HashMap::new(),
                    later: None,
                    links: &HashMap::new(),
                    macros: &HashMap::new(),
                    steps: &steps,
                };
                let extensions = Extensions {
                    emphasis: true,
                    scripts: true,
                    smart: true,
                    smart_quotes: true,
                    ..Extensions::default()
                };
                let below = format!("- {}7{end}", "a =b ".repeat(size));
                let text = unit.repeat(size) + "\n";
                let opening = Opening::AtStart;
                parse_above(
                    &text,
                    Some(&below),
                    HashSet::new(),
                    opening,
                    extensions,
                    &notes,
                );
                // Well within the steps that a document of this size gets.
                let taken = usize::MAX - steps.get();
                let allowed = (text.len() + below.len()) * 16 + 100_000;
                assert!(taken < allowed, "{unit}: {taken} of {allowed}");
            });
        }
    }

    #[test]
    fn open_notes_and_markup_in_parts_take_linear_time() {
        for (unit, end) in [
            ("[fn:: ", ""),
            ("[fn:x: b ", ""),
            ("[fn:: *b ", ""),
            ("[fn:: 'b \"c /d ", ""),
            ("[fn:: *a_{b /c/} ", ""),
            ("[fn:: a ", "]"),
            ("*a\n[fn:: b_{/c/}\n", ""),
            ("*a_{", "}*"),
            ("*a [[u][b ", ""),
            ("*a_{/b/} ", ""),
            ("*a [cite:/b/ @k] ", ""),
            ("*a_{b } ", ""),
            ("a_{b }", ""),
            ("*a_{b }c_{/d/}", ""),
            ("*[cite:b @k;/c/ @j]", ""),
            ("[[u][]] a ", "\nb]]"),
            ("[[u][]] a ", ""),
            ("[[u][]] a\n", ""),
            ("[[u][]] a\nb]] ", ""),
            ("*[[u][]] a\nb]] ", ""),
        ] {
            let limit = std::time::Duration::from_secs(10);
            crate::linear_time::assert_linear(unit, 2_000, limit, |size| {
                let steps = Cell::new(usize::MAX);
                let notes = Notes {
                    definitions: &HashMap::new(),
                    later: None,
                    links: &HashMap::new(),
                    macros: &HashMap::new(),
                    steps: &steps,
                };
                let extensions = Extensions {
                    emphasis: true,
                    scripts: true,
                    notes: true,
                    citations: true,
                    smart: true,
                    smart_quotes: true,
                    ..Extensions::default()
                };
                let text = unit.repeat(size) + &end.repeat(size);
                parse(&text, Opening::AtStart, extensions, &notes);
            });
        }
    }

    #[test]
    fn text_of_the_line_below_is_never_taken_in() {
        let steps = Cell::new(1_000_000);
        let notes = Notes {
            definitions: &HashMap::new(),
            later: None,
            links: &HashMap::new(),
            macros: &HashMap::new(),
            steps: &steps,
        };
        let extensions = Extensions {
            emphasis: true,
            smart: true,
            smart_quotes: true,
            ..Extensions::default()
        };
        // All of the markup closes there, but the paragraph ends before it.
        for source in [
            "x *=a b\n",
            "x *=a *=b\n",
            "x \"*=a \"*=b\n",
            "x '*=a *=b\n",
        ] {
            let inlines = parse_above(
                source,
                Some("- 7=* below' \""),
                HashSet::new(),
                Opening::AtStart,
                extensions,
                &notes,
            );
            let text = stringify(&inlines);
            assert!(!text.contains('7') && !text.contains("below"), "{text}");
            assert!(text.contains('a') && text.contains('b'), "{text}");
        }
    }

    #[test]
    fn markup_that_fails_only_where_it_is_too_deep_is_read_further_out() {
        let steps = Cell::new(1_000_000);
        let notes = Notes {
            definitions: &HashMap::new(),
            later: None,
            links: &HashMap::new(),
            macros: &HashMap::new(),
            steps: &steps,
        };
        let extensions = Extensions {
            emphasis: true,
            scripts: true,
            ..Extensions::default()
        };
        let text = "*a ".repeat(MAX_DEPTH + 10) + "*_b_*";
        let inlines = parse(&text, Opening::AtStart, extensions, &notes);
        let b = Inline::Underline(vec![Inline::Str("b".to_owned())]);
        assert_eq!(inlines.last(), Some(&Inline::Strong(vec![b])));
    }

    #[test]
    fn commands_whose_arguments_do_not_end_take_linear_time() {
        for unit in [
            "\\emph\\begin{equation} ",
            "\\emph\\begin{equation} {\\end{equation} ",
            "\\foo{\\begin{equation}} ",
            "\\footnote{\\begin{q}} ",
            "\\begin{equation} ",
            "\\foo[{x ",
            "\\emph\\emph",
        ] {
            let limit = std::time::Duration::from_secs(10);
            crate::linear_time::assert_linear(unit, 20_000, limit, |size| {
                let steps = Cell::new(usize::MAX);
                let notes = Notes {
                    definitions: &HashMap::new(),
                    later: None,
                    links: &HashMap::new(),
                    macros: &HashMap::new(),
                    steps: &steps,
                };
                let extensions = Extensions {
                    entities: true,
                    ..Extensions::default()
                };
                let inlines = parse(&unit.repeat(size), Opening::AtStart, extensions, &notes);
                assert!(!inlines.is_empty());
            });
        }
    }
}
