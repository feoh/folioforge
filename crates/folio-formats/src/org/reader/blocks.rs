//! Org headings, lists, tables, greater blocks and document settings.

use super::includes::Files;
use super::inlines::{self, Notes, Opening};
use super::run_on::RunOns;
use super::{Extensions, MAX_NESTING, steps_for};
use crate::layout::blocks::{children_mut, edit_inline_lists};
use crate::registry::FormatError;
use crate::tiki::identifiers::{IdentifierOptions, IdentifierRegistry};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, ListAttributes,
    ListNumberDelimiter, ListNumberStyle, MetaValue, Row, Table, TableBody, TableFoot, TableHead,
};
use folio_core::resource::ConversionContext;
use std::borrow::Cow;
use std::cell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ops::Range;

/// How many keywords before a block in a list are looked at.
const MAX_AFFILIATED: usize = 64;

/// Marks a link to a name until the anchors of the document are known.
pub(super) const NAMED_LINK: &str = "folioforge-named-link";

/// Marks a reference to a note until all notes are read.
pub(super) const NAMED_NOTE: &str = "folioforge-named-note";

/// Headings below this level become list items.
const HEADING_LEVELS: usize = 3;

pub(super) fn read_document(
    lines: &[&str],
    extensions: Extensions,
    context: &mut ConversionContext,
) -> Result<Document, FormatError> {
    let mut state = State {
        files: Files::new(context, lines),
        extensions,
        metadata: Vec::new(),
        include_places: Vec::new(),
        labels: HashSet::new(),
        note_settings: VecDeque::new(),
        notes: HashMap::new(),
        heading_names: Vec::new(),
        todo: Vec::new(),
        done: Vec::new(),
        heading_levels: HEADING_LEVELS,
        show_todo: true,
        show_tags: true,
        affiliated: Affiliated::default(),
        depth: 0,
        links: HashMap::new(),
        macros: HashMap::new(),
        steps: cell::Cell::new(steps_for(lines)),
        items: 0,
        lists: 0,
        starts_item: false,
        starts_part: false,
        follows_list: false,
        last_line: address(lines.last()),
        text_depth: 0,
        note_places: HashSet::new(),
        shielded: HashSet::new(),
        continued: HashSet::new(),
        apart: HashSet::new(),
        run_ons: RunOns::default(),
        headings_below: HashMap::new(),
        lost_indentation: HashMap::new(),
        unclosed: HashSet::new(),
        results: None,
    };
    let body = state.read_notes(lines, false);
    state.starts_part = true;
    let blocks = body.and_then(|body| {
        let pairs = body.windows(2).filter(|pair| heading(pair[1]).is_some());
        state.headings_below = pairs
            .map(|pair| (end_address(pair[0]), pair[1].to_owned()))
            .collect();
        state.sections(&body)
    });
    state.files.report_warnings();
    let mut blocks = blocks?;
    let mut metadata = state.joined_metadata();
    let mut properties = file_properties(lines).unwrap_or_default();
    // The first property with a name counts, and before any keyword.
    properties.reverse();
    metadata.extend(properties);
    state.name_headings(metadata.get("title"), &mut blocks);
    let mut anchors = HashSet::new();
    collect_anchors(&blocks, &mut anchors);
    for value in metadata.values() {
        match value {
            MetaValue::Inlines(inlines) => {
                collect_anchors(&[Block::Plain(inlines.clone())], &mut anchors);
            }
            MetaValue::Blocks(blocks) => collect_anchors(blocks, &mut anchors),
            _ => {}
        }
    }
    resolve_names(&mut blocks, &anchors);
    for value in metadata.values_mut() {
        match value {
            MetaValue::Inlines(inlines) => {
                let mut text = [Block::Plain(std::mem::take(inlines))];
                resolve_names(&mut text, &anchors);
                if let [Block::Plain(text)] = &mut text {
                    *inlines = std::mem::take(text);
                }
            }
            MetaValue::Blocks(blocks) => resolve_names(blocks, &anchors),
            _ => {}
        }
    }
    if state.steps.get() == 0 {
        return Err(FormatError::new(
            "org",
            "the markup is too ambiguous to read",
        ));
    }
    let mut document = Document::empty();
    document.api_version = vec![1, 23, 1, 2];
    document.metadata = metadata;
    document.blocks = blocks;
    Ok(document)
}

/// Where a line is in the text, which tells it from others that are alike.
pub(super) fn address(line: Option<&&str>) -> usize {
    line.map_or(0, |line| line.as_ptr() as usize)
}

/// Where a line ends in the text.
fn end_address(line: &str) -> usize {
    line.as_bytes().as_ptr_range().end as usize
}

/// Keywords that describe the element after them.
#[derive(Default)]
struct Affiliated {
    source: Vec<String>,
    name: String,
    caption: Vec<String>,
    attributes: Vec<(String, String)>,
}

pub(super) struct State<'c> {
    pub(super) files: Files<'c>,
    pub(super) extensions: Extensions,
    /// Metadata with its place in the text.
    metadata: Vec<(Vec<usize>, String, MetaValue)>,
    /// The addresses of the keywords that include the text, outermost first.
    pub(super) include_places: Vec<usize>,
    /// The labels of all notes in the text, also of those not read yet.
    labels: HashSet<String>,
    /// Settings in notes with their addresses, which also apply to the text
    /// below the note.
    pub(super) note_settings: VecDeque<(usize, String)>,
    notes: HashMap<String, Vec<Block>>,
    /// The headings read so far, which have a place in this list for a name.
    heading_names: Vec<HeadingName>,
    /// The words of all `#+todo` lines so far; without any, TODO and DONE.
    todo: Vec<String>,
    done: Vec<String>,
    heading_levels: usize,
    show_todo: bool,
    show_tags: bool,
    affiliated: Affiliated,
    pub(super) depth: usize,
    links: HashMap<String, String>,
    macros: HashMap<String, String>,
    pub(super) steps: cell::Cell<usize>,
    /// How many list items are around the text.
    items: usize,
    /// The same with the items of definition lists.
    pub(super) lists: usize,
    /// Whether the next line is the text beside a list marker, which starts a
    /// paragraph even if it looks like a comment, a keyword or a table.
    starts_item: bool,
    /// Nothing was read since a part of the text began that Pandoc reads by
    /// itself, or since one ended. A text here has [`Opening::Anywhere`].
    pub(super) starts_part: bool,
    /// The next element comes right after a list.
    follows_list: bool,
    /// The address of the last line of the text.
    pub(super) last_line: usize,
    /// The depth around the text, which an included file adds to.
    pub(super) text_depth: usize,
    /// The addresses of the empty lines that stand for notes.
    note_places: HashSet<usize>,
    /// The addresses of lines that delimited blocks contain.
    shielded: HashSet<usize>,
    /// The addresses of lines that a line break takes into the text above.
    continued: HashSet<usize>,
    /// Lines that start with the label of a note but define none. Each starts
    /// a paragraph.
    apart: HashSet<usize>,
    /// Texts that go on over what would be other elements.
    pub(super) run_ons: RunOns,
    /// The headings right below other lines, by where those end.
    headings_below: HashMap<usize, String>,
    /// By the address of a line, see [`State::lost_indentation`].
    pub(super) lost_indentation: HashMap<usize, usize>,
    /// Closing lines that are missing, with the last line looked at.
    pub(super) unclosed: HashSet<(String, usize)>,
    /// Code came last, and whether its results are hidden.
    results: Option<bool>,
}

type NoteSource<'a> = Vec<(String, Vec<&'a str>)>;

/// Whether the text starts with an inline note that Pandoc takes for the label
/// of a note: one without spaces.
fn starts_with_inline_note(text: &str) -> bool {
    let label = text
        .strip_prefix("[fn:")
        .and_then(|rest| rest.split_once(']'));
    label.is_some_and(|(label, _)| label.contains(':') && !label.contains([' ', '\t']))
}

pub(super) fn note_start(line: &str) -> Option<(&str, &str)> {
    let (label, rest) = line.strip_prefix('[')?.split_once(']')?;
    let plain = match label.strip_prefix("fn:") {
        Some(name) => !name.is_empty() && !name.contains([':', ' ']),
        None => !label.is_empty() && label.bytes().all(|ch| ch.is_ascii_digit()),
    };
    plain.then_some((label, rest))
}

pub(super) fn heading(line: &str) -> Option<(usize, &str)> {
    let stars = line.len() - line.trim_start_matches('*').len();
    let rest = &line[stars..];
    (stars > 0 && rest.starts_with(' ')).then(|| (stars, rest.trim_start()))
}

/// `#+name: value`, with the name in lower case.
pub(super) fn keyword(line: &str) -> Option<(String, &str)> {
    let rest = line.trim_start().strip_prefix("#+")?;
    let end = rest.find([':', ' ', '\t'])?;
    if !rest[end..].starts_with(':') || end == 0 {
        return None;
    }
    Some((rest[..end].to_lowercase(), rest[end + 1..].trim()))
}

/// The value of a keyword that sets metadata with markup in it.
pub(super) fn inline_metadata(line: &str) -> Option<&str> {
    keyword(line)
        .filter(|(name, _)| is_inline_metadata(name))
        .map(|(_, value)| value)
}

fn is_inline_metadata(name: &str) -> bool {
    matches!(
        name,
        "title"
            | "subtitle"
            | "author"
            | "date"
            | "keywords"
            | "description"
            | "institute"
            | "nocite"
            | "header-includes"
    )
}

/// Whether the line is a keyword that describes the element below it.
fn is_affiliated(line: &str) -> bool {
    keyword(line).is_some_and(|(name, _)| {
        matches!(name.as_str(), "name" | "label" | "caption") || name.starts_with("attr_")
    })
}

/// The names and values in an `#+options:` line.
fn export_options(value: &str) -> impl Iterator<Item = (&str, &str)> {
    value
        .split_whitespace()
        .filter_map(|option| option.rsplit_once(':'))
}

/// What Pandoc does not understand in an `#+options:` line.
fn unknown_options(value: &str) -> Vec<&str> {
    /// Options that are read, or passed over without a word, with any value.
    const KNOWN: &[&str] = &[
        "'",
        "*",
        "-",
        ":",
        "<",
        "\\n",
        "^",
        "arch",
        "author",
        "c",
        "creator",
        "date",
        "e",
        "email",
        "f",
        "inline",
        "num",
        "p",
        "pri",
        "prop",
        "stat",
        "tags",
        "tasks",
        "tex",
        "timestamp",
        "title",
        "toc",
        "todo",
        "|",
    ];
    let mut unknown = Vec::new();
    let mut rest = value.trim_start();
    while !rest.is_empty() {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let option = &rest[..end];
        let mut next = end;
        if let Some(drawers) = rest.strip_prefix("d:(") {
            // A list with spaces in it.
            let close = drawers.find(')').map_or(end, |close| "d:(".len() + close);
            next = rest[close..]
                .find(char::is_whitespace)
                .map_or(rest.len(), |end| close + end);
        } else if let Some(level) = option.strip_prefix("H:")
            && level.starts_with(|ch: char| ch.is_ascii_digit())
        {
            let after = level.trim_start_matches(|ch: char| ch.is_ascii_digit());
            unknown.extend(Some(after).filter(|after| !after.is_empty()));
        } else {
            let is_known = |name: &&str| {
                let value = option
                    .strip_prefix(*name)
                    .and_then(|rest| rest.strip_prefix(':'));
                value.is_some_and(|value| !value.is_empty())
            };
            if !KNOWN.iter().chain(&["d"]).any(is_known) {
                unknown.push(option);
            }
        }
        rest = rest[next..].trim_start();
    }
    unknown
}

pub(super) fn block_start(line: &str) -> Option<(String, &str)> {
    let rest = line.trim_start().strip_prefix("#+")?;
    let start = rest
        .get(..6)
        .filter(|start| start.eq_ignore_ascii_case("begin_"))?;
    let rest = &rest[start.len()..];
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    (end > 0).then(|| (rest[..end].to_lowercase(), rest[end..].trim()))
}

pub(super) fn drawer_start(line: &str) -> Option<&str> {
    let name = line.trim().strip_prefix(':')?.strip_suffix(':')?;
    let plain = name
        .chars()
        .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'));
    plain.then_some(name)
}

fn is_rule(line: &str) -> bool {
    let line = line.trim();
    line.len() >= 5 && line.chars().all(|ch| ch == '-')
}

#[derive(Clone, Copy)]
pub(super) struct ItemStart {
    ordered: bool,
    /// How the item is numbered, as far as the `fancy_lists` extension tells.
    style: ListNumberStyle,
    delimiter: ListNumberDelimiter,
    pub(super) indent: usize,
    /// Columns before the text of the item.
    offset: usize,
}

impl ItemStart {
    fn of(line: &str, extensions: Extensions) -> Option<Self> {
        let text = line.trim_start_matches([' ', '\t']);
        let margin = line.len() - text.len();
        // Tabs that are preserved do not count as indentation.
        let indent = line[..margin].matches(' ').count();
        let digits = text.len()
            - text
                .trim_start_matches(|ch: char| ch.is_ascii_digit())
                .len();
        let letter = text
            .chars()
            .next()
            .filter(|ch| extensions.fancy_lists && ch.is_ascii_alphabetic());
        let label = if letter.is_some() { 1 } else { digits };
        let delimiter = text[label..].chars().next().filter(|_| label > 0);
        let (ordered, width) = if matches!(delimiter, Some('.' | ')')) {
            (true, label + 1)
        } else if text.starts_with(['-', '+']) || (indent > 0 && text.starts_with('*')) {
            (false, 1)
        } else {
            return None;
        };
        let rest = &text[width..];
        (rest.is_empty() || rest.starts_with([' ', '\t'])).then_some(Self {
            ordered,
            style: match letter {
                Some('a'..='z') => ListNumberStyle::LowerAlpha,
                Some(_) => ListNumberStyle::UpperAlpha,
                None => ListNumberStyle::Decimal,
            },
            delimiter: match delimiter {
                Some(')') => ListNumberDelimiter::OneParen,
                _ => ListNumberDelimiter::Period,
            },
            indent,
            offset: margin + width + usize::from(!rest.is_empty()),
        })
    }

    fn is_definition(&self, line: &str) -> bool {
        !self.ordered && (line.contains(" :: ") || line.trim_end().ends_with(" ::"))
    }

    /// Whether the list that starts with this item, on `line`, has terms.
    pub(super) fn starts_definitions(&self, line: &str) -> bool {
        let (_, text) = self.counted_text(line);
        let is_unnamed = text
            .strip_prefix("::")
            .is_some_and(|rest| !rest.contains(" ::"));
        self.is_definition(line) && !is_unnamed
    }

    /// Whether this item, on `line`, belongs to the list that `first` starts.
    pub(super) fn continues(&self, first: &Self, line: &str, definitions: bool) -> bool {
        self.indent == first.indent
            && self.ordered == first.ordered
            && (!definitions || self.is_definition(line))
    }

    /// The text beside the marker, or that beside the term.
    pub(super) fn text<'a>(&self, line: &'a str, definitions: bool) -> &'a str {
        let (_, text) = self.counted_text(line);
        let after_term = text.split_once(" ::").filter(|_| definitions);
        after_term.map_or(text, |(_, text)| text).trim_start()
    }

    /// The counter beside the marker, as in `[@3]`, and the text after it.
    fn counted_text<'a>(&self, line: &'a str) -> (Option<i64>, &'a str) {
        let text = line[self.offset.min(line.len())..].trim_start();
        text.strip_prefix("[@")
            .and_then(|text| text.split_once(']'))
            .and_then(|(number, rest)| Some((Some(counter(number)?), rest.trim_start())))
            .unwrap_or((None, text))
    }
}

pub(super) fn source_language(name: &str) -> String {
    match name {
        "C" => "c",
        "C++" => "cpp",
        "emacs-lisp" => "commonlisp",
        "js" => "javascript",
        "lisp" => "commonlisp",
        "R" => "r",
        "sh" => "bash",
        "sqlite" => "sql",
        name => name,
    }
    .to_owned()
}

/// The number that `[@counter]` sets, which can be a letter.
fn counter(source: &str) -> Option<i64> {
    match source.as_bytes() {
        [letter] if letter.is_ascii_alphabetic() => {
            Some(i64::from(letter.to_ascii_lowercase() - b'a') + 1)
        }
        digits if digits.iter().all(u8::is_ascii_digit) => source.parse().ok(),
        _ => None,
    }
}

fn plain_list() -> ListAttributes {
    ListAttributes {
        start: 1,
        style: ListNumberStyle::DefaultStyle,
        delimiter: ListNumberDelimiter::DefaultDelim,
    }
}

fn class_attr(classes: &[&str]) -> Attr {
    Attr {
        classes: classes.iter().map(|class| (*class).to_owned()).collect(),
        ..Attr::empty()
    }
}

/// What a heading is named after.
enum HeadingName {
    Given(String),
    Title(Vec<Inline>),
}

struct Heading {
    title: Vec<Inline>,
    /// The title without its state and tags, which name the section.
    name: Vec<Inline>,
    attr: Attr,
    tags: Vec<String>,
}

impl State<'_> {
    /// Apply the export settings in the text, read its notes and return the
    /// rest. The other settings apply to the text after them.
    pub(super) fn read_notes<'a>(
        &mut self,
        lines: &[&'a str],
        included: bool,
    ) -> Result<Vec<&'a str>, FormatError> {
        let extensions = self.extensions;
        let words = (self.todo.clone(), self.done.clone());
        let (links, macros) = (self.links.clone(), self.macros.clone());
        self.find_run_ons(lines, included);
        // Settings inside a formula are a part of it.
        let elements: Vec<&str> = lines
            .iter()
            .copied()
            .filter(|line| !self.run_ons.contains(line))
            .collect();
        if !included {
            for line in outside_literal_blocks(&elements) {
                self.export_settings(line)?;
            }
        }
        self.shield_blocks(lines);
        let mut notes = Vec::new();
        let unclosed = std::mem::take(&mut self.unclosed);
        let body = self.split_notes(lines, lines, 0, &mut notes);
        self.unclosed = unclosed;
        self.labels
            .extend(notes.iter().map(|(label, _)| label.clone()));
        let note_settings = notes
            .iter()
            .flat_map(|(_, contents)| contents)
            .filter(|line| keyword(line).is_some() && !self.run_ons.contains(line))
            .map(|line| (line.as_ptr() as usize, (*line).to_owned()))
            .collect();
        let mut before_note = elements.iter().peekable();
        // A note does not know the others.
        let mut read = Vec::new();
        for (label, contents) in notes {
            while let Some(line) = before_note.next_if(|line| line.as_ptr() <= contents[0].as_ptr())
            {
                self.settings(line);
            }
            self.starts_part = false;
            let mut blocks = self.blocks(&contents)?;
            if included
                && let (Some(last), Some(end)) = (blocks.last_mut(), contents.last())
                && lines.last().is_some_and(|line| {
                    line.as_bytes().as_ptr_range().end == end.as_bytes().as_ptr_range().end
                })
            {
                // The included file ends inside this note.
                tighten(std::slice::from_mut(last));
            }
            read.push((address(contents.last()), label, blocks));
        }
        for line in before_note {
            self.settings(line);
        }
        // Of notes with one label the last to end counts, so not one in a block
        // inside of another.
        read.sort_by_key(|(end, ..)| *end);
        let read = read.into_iter().map(|(_, label, blocks)| (label, blocks));
        self.notes.extend(read);
        for (name, source) in inline_notes(&elements) {
            let label = format!("fn:{name}");
            if !self.notes.contains_key(&label) {
                let contents = vec![Block::Para(self.inlines(source, Opening::AtStart))];
                self.notes.insert(label, contents);
            }
        }
        self.extensions = extensions;
        (self.todo, self.done) = words;
        (self.links, self.macros) = (links, macros);
        self.note_settings = note_settings;
        Ok(body)
    }

    fn inlines(&self, source: &str, opening: Opening) -> Vec<Inline> {
        inlines::parse(source, opening, self.extensions, &self.context())
    }

    /// Where markup may open in the text of this line, the next one to be read.
    pub(super) fn take_opening(&mut self, line: &str) -> Opening {
        let starts_part = std::mem::take(&mut self.starts_part);
        if starts_part && !line.starts_with([' ', '\t']) && self.lost_indentation(line) == 0 {
            Opening::Anywhere
        } else {
            Opening::AtStart
        }
    }

    fn caption(&self, lines: &[String]) -> Vec<Inline> {
        let mut text = lines.join(" ");
        if text.ends_with("\\\\") {
            // The line end is a part of the line break.
            text.push('\n');
        }
        self.inlines(&text, Opening::Anywhere)
    }

    fn context(&self) -> Notes<'_> {
        Notes {
            definitions: &self.notes,
            later: None,
            links: &self.links,
            macros: &self.macros,
            steps: &self.steps,
        }
    }

    /// Lines inside delimited blocks start no section.
    fn shield_blocks(&mut self, lines: &[&str]) {
        let mut ends = BlockEnds::new(lines);
        let mut at = 0;
        while at < lines.len() {
            if self.run_ons.contains(lines[at]) {
                at += 1;
                continue;
            }
            let end = block_start(lines[at]).and_then(|(name, _)| ends.after(&name, at));
            // Nor does a line that a line break runs into.
            let is_text = !self.interrupts(lines[at]);
            if is_text
                && lines[at].trim_end().ends_with("\\\\")
                && let Some(next) = lines.get(at + 1)
            {
                self.shielded.insert(next.as_ptr() as usize);
                self.continued.insert(next.as_ptr() as usize);
            }
            if let Some(end) = end {
                for line in &lines[at + 1..end] {
                    self.shielded.insert(line.as_ptr() as usize);
                }
                at = end;
            }
            at += 1;
        }
    }

    /// Take the note definitions out of the text, also out of the blocks in it.
    /// Notes are looked for in `seen`, which are the lines of `shown` without
    /// the indentation of the block around them.
    fn split_notes<'a>(
        &mut self,
        shown: &[&'a str],
        seen: &[&'a str],
        depth: usize,
        notes: &mut NoteSource<'a>,
    ) -> Vec<&'a str> {
        let mut body = Vec::new();
        let mut at = 0;
        while at < seen.len() {
            let line = seen[at];
            if self.run_ons.contains(line) {
                body.push(shown[at]);
                at += 1;
                continue;
            }
            if depth > 0 && heading(line).is_some() {
                // It ends the text of the block.
                body.extend(&shown[at..]);
                break;
            }
            if let Some((label, first)) = self.defined_note(seen, at) {
                let end = self.note_end(first, seen, at);
                let mut contents = vec![first];
                contents.extend(&seen[at + 1..end]);
                body.push(&first[..0]);
                self.note_places.insert(address(body.last()));
                let place = notes.len();
                notes.push((label.to_owned(), Vec::new()));
                if depth < MAX_NESTING {
                    // Which ends are missing is only known from here on.
                    let unclosed = std::mem::take(&mut self.unclosed);
                    contents = self.split_notes(&contents, &contents, depth + 1, notes);
                    self.unclosed = unclosed;
                }
                notes[place].1 = contents;
                at = end;
                continue;
            }
            if note_start(line).is_some() && !self.is_continued(line) {
                self.apart.insert(line.as_ptr() as usize);
            }
            body.push(shown[at]);
            at += 1;
            if let Some(length) = self.part_length(line, &seen[at - 1..]) {
                let end = at + length - 2;
                let is_block = block_start(line);
                let is_read = is_block.as_ref().is_none_or(|(name, _)| !is_unread(name));
                if is_read && depth < MAX_NESTING {
                    let inner = if is_block.is_some() {
                        dedent(&seen[at..end])
                    } else {
                        seen[at..end].to_vec()
                    };
                    body.extend(self.split_notes(&shown[at..end], &inner, depth + 1, notes));
                } else {
                    body.extend(&shown[at..end]);
                }
                body.push(shown[end]);
                at = end + 1;
            }
        }
        body
    }

    /// The length of the delimited block or drawer at the top, which starts
    /// with `first`.
    fn part_length(&mut self, first: &str, lines: &[&str]) -> Option<usize> {
        let closing = match block_start(first) {
            Some((name, arguments)) if name == "example" && !arguments.is_empty() => return None,
            Some((name, _)) => format!("#+end_{name}"),
            None => return drawer_start(first).and_then(|_| Some(self.drawer_end(lines)? + 1)),
        };
        Some(self.closing_line(lines, &closing)? + 1)
    }

    /// The line that ends the drawer at the top, which can have the name END.
    pub(super) fn drawer_end(&mut self, lines: &[&str]) -> Option<usize> {
        Some(self.closing_line(&lines[1..], ":end:")? + 1)
    }

    /// The line after the note that starts at `at` with the text `first`. Two
    /// empty lines end it, or one after a block. Those inside a block or a list
    /// do not.
    fn note_end(&mut self, first: &str, lines: &[&str], at: usize) -> usize {
        let mut blank = 0;
        let mut first = Some(first);
        let mut at = at;
        while at < lines.len() {
            let is_first = first.is_some();
            let line = first.take().unwrap_or(lines[at]);
            if !is_first {
                if self.run_ons.contains(line) {
                    blank = 0;
                    at += 1;
                    continue;
                }
                if note_start(line).is_some() && !self.is_continued(line)
                    || self.section_heading(line).is_some()
                {
                    break;
                }
            }
            if let Some(item) = self.item_start(line) {
                blank = 0;
                at += self.item_length(&lines[at..], item.indent).0;
                continue;
            }
            if let Some(length) = self.part_length(line, &lines[at..]) {
                blank = usize::from(block_start(line).is_some());
                at += length;
                continue;
            }
            blank = if keyword(line)
                .is_some_and(|(name, _)| matches!(name.as_str(), "options" | "macro"))
            {
                1
            } else if line.trim().is_empty() && !is_first {
                blank + 1
            } else {
                0
            };
            if blank == 2 {
                break;
            }
            at += 1;
        }
        at
    }

    /// Whether a line break in the line above takes this one into its text.
    fn is_continued(&self, line: &str) -> bool {
        self.continued.contains(&(line.as_ptr() as usize))
    }

    /// The label of the note that this line defines and the text beside it.
    pub(super) fn defined_note<'a>(
        &self,
        lines: &[&'a str],
        at: usize,
    ) -> Option<(&'a str, &'a str)> {
        let (label, first) = note_start(lines[at])?;
        Some((label, first.trim_start())).filter(|(_, first)| {
            let text = *first;
            let follows = lines
                .get(at + 1)
                .is_some_and(|line| !line.trim().is_empty());
            !self.run_ons.contains(lines[at])
                && !self.is_continued(lines[at])
                && heading(text).is_none()
                && note_start(text).is_none()
                && !starts_with_inline_note(text)
                && (!text.is_empty() || follows)
        })
    }

    /// The title of the heading at the top, or the value of a keyword, which
    /// a formula can take over the lines below, and how many lines it takes.
    fn whole_title<'t>(&self, title: &'t str, lines: &[&'t str]) -> (Cow<'t, str>, usize) {
        let below = lines[1..]
            .iter()
            .take_while(|line| self.run_ons.contains(line))
            .count();
        if below == 0 && !title.trim_end().ends_with("\\\\") {
            return (Cow::Borrowed(title), 1);
        }
        let start = title.as_ptr() as usize - lines[0].as_ptr() as usize;
        let mut whole = lines[0][start..].to_owned();
        for line in &lines[1..=below] {
            whole.push('\n');
            whole.push_str(line);
        }
        whole.truncate(whole.trim_end().len());
        if whole.ends_with("\\\\") {
            // The line end is a part of the line break.
            whole.push('\n');
        }
        (Cow::Owned(whole), 1 + below)
    }

    /// The heading in a line of the document's own text.
    fn section_heading<'t>(&self, line: &'t str) -> Option<(usize, &'t str)> {
        heading(line).filter(|_| {
            !self.shielded.contains(&(line.as_ptr() as usize)) && !self.run_ons.contains(line)
        })
    }

    fn section_end(&self, lines: &[&str], at: usize, level: usize) -> usize {
        lines[at + 1..]
            .iter()
            .position(|line| {
                self.section_heading(line)
                    .is_some_and(|(other, _)| other <= level)
            })
            .map_or(lines.len(), |offset| at + 1 + offset)
    }

    /// The line that ends what `lines` start. Text without one is not
    /// searched again.
    pub(super) fn closing_line(&mut self, lines: &[&str], closing: &str) -> Option<usize> {
        let key = (closing.to_owned(), lines.last()?.as_ptr() as usize);
        if self.unclosed.contains(&key) {
            return None;
        }
        let found = lines
            .iter()
            .position(|line| line.trim().eq_ignore_ascii_case(closing));
        if found.is_none() {
            self.unclosed.insert(key);
        }
        found
    }

    /// Settings that apply to the whole document, wherever they are, also in
    /// the files that it includes.
    pub(super) fn export_settings(&mut self, line: &str) -> Result<(), FormatError> {
        let value = match keyword(line) {
            Some((name, value)) if name == "options" => value,
            Some((name, value)) if name == "include" => return self.included_settings(value),
            _ => return Ok(()),
        };
        for (name, setting) in export_options(value) {
            let enabled = setting != "nil";
            match name {
                "todo" => self.show_todo = enabled,
                "tags" => self.show_tags = enabled,
                "H" => self.heading_levels = setting.parse().unwrap_or(HEADING_LEVELS),
                _ => {}
            }
        }
        Ok(())
    }

    /// Settings that apply to the text after them.
    fn settings(&mut self, line: &str) {
        let Some((name, value)) = keyword(line) else {
            return;
        };
        match name.as_str() {
            "options" => self.reader_options(value),
            "link" => {
                if let Some((name, format)) = value.trim().split_once(char::is_whitespace) {
                    self.links.insert(name.to_owned(), format.trim().to_owned());
                }
            }
            "macro" => {
                let (name, body) = value
                    .trim()
                    .split_once(char::is_whitespace)
                    .unwrap_or((value.trim(), ""));
                self.macros
                    .insert(name.to_lowercase(), body.trim().to_owned());
            }
            "todo" | "seq_todo" | "typ_todo" => {
                let (todo, done) = value
                    .split_once('|')
                    .unwrap_or_else(|| value.trim().rsplit_once(' ').unwrap_or(("", value)));
                let split = |words: &str| words.split_whitespace().map(str::to_owned).collect();
                let (todo, done): (Vec<_>, Vec<_>) = (split(todo), split(done));
                self.todo.extend(todo);
                self.done.extend(done);
            }
            _ => {}
        }
    }

    pub(super) fn reader_options(&mut self, value: &str) {
        for (name, setting) in export_options(value) {
            let enabled = setting != "nil";
            match name {
                "^" => {
                    self.extensions.scripts = enabled;
                    self.extensions.braced_scripts_only = setting == "{}";
                }
                "-" => self.extensions.special_strings = enabled,
                "'" => self.extensions.smart_quotes = enabled,
                "e" => self.extensions.entities = enabled,
                "*" => self.extensions.emphasis = enabled,
                "f" => self.extensions.notes = enabled,
                _ => {}
            }
        }
    }

    /// Keep document metadata; `false` when the keyword is not metadata.
    fn meta(&mut self, name: &str, value: &str, line: &str) -> bool {
        let raw = |format: &str| {
            MetaValue::Inlines(vec![Inline::RawInline(format.into(), value.to_owned())])
        };
        let contents = match name {
            "latex_header" => raw("latex"),
            "html_head" => raw("html"),
            "language" | "email" | "creator" | "latex_class" | "bibliography" => {
                MetaValue::String(value.to_owned())
            }
            "todo" | "seq_todo" | "typ_todo" => return !value.is_empty(),
            "options" => {
                for option in unknown_options(value) {
                    self.files.warn_of_option(option, value.as_ptr() as usize);
                }
                return true;
            }
            "macro" | "link" => return true,
            name if is_inline_metadata(name) => {
                let context = Notes {
                    later: Some(&self.labels),
                    ..self.context()
                };
                MetaValue::Inlines(inlines::parse(
                    value,
                    Opening::AtStart,
                    self.extensions,
                    &context,
                ))
            }
            _ => return false,
        };
        self.keep_metadata(name, contents, line);
        true
    }

    fn keep_metadata(&mut self, name: &str, contents: MetaValue, line: &str) {
        let mut place = self.include_places.clone();
        place.push(line.as_ptr() as usize);
        self.metadata.push((place, name.to_owned(), contents));
    }

    /// The metadata of the document in the order of the text. All notes are
    /// known now.
    fn joined_metadata(&mut self) -> BTreeMap<String, MetaValue> {
        let mut found = std::mem::take(&mut self.metadata);
        found.sort_by(|(one, ..), (other, ..)| one.cmp(other));
        let mut joined: BTreeMap<String, MetaValue> = BTreeMap::new();
        for (_, name, mut contents) in found {
            if let MetaValue::Inlines(inlines) = &mut contents {
                self.insert_notes(inlines);
            }
            let is_raw = matches!(name.as_str(), "latex_header" | "html_head");
            let key = match name.as_str() {
                "latex_header" | "html_head" => "header-includes",
                "language" => "lang",
                "latex_class" => "documentclass",
                name => name,
            };
            let earlier = joined.remove(key);
            let value = match (earlier, contents) {
                (earlier, contents) if is_raw || name == "bibliography" => {
                    let mut values = match earlier {
                        Some(MetaValue::List(values)) => values,
                        Some(value) => vec![value],
                        None => Vec::new(),
                    };
                    values.push(contents);
                    MetaValue::List(values)
                }
                (Some(MetaValue::List(values)), MetaValue::Inlines(last)) => {
                    let mut all = Vec::new();
                    for value in values {
                        if let MetaValue::Inlines(inlines) = value {
                            all.extend(inlines);
                            all.push(Inline::SoftBreak);
                        }
                    }
                    all.extend(last);
                    MetaValue::Inlines(all)
                }
                (Some(MetaValue::Inlines(mut all)), MetaValue::Inlines(last))
                    if !all.is_empty() =>
                {
                    all.push(Inline::SoftBreak);
                    all.extend(last);
                    MetaValue::Inlines(all)
                }
                (_, contents) => contents,
            };
            joined.insert(key.to_owned(), value);
        }
        joined
    }

    /// Replace the references to notes that were not known before.
    fn insert_notes(&self, inlines: &mut [Inline]) {
        for inline in inlines {
            match inline {
                Inline::Span(attr, _) if attr.classes == [NAMED_NOTE] => {
                    let note = self.notes.get(&attr.identifier);
                    *inline = match note.and_then(crate::repetition::copy) {
                        Some(contents) => Inline::Note(contents),
                        None => Inline::Str(format!("[{}]", attr.identifier)),
                    };
                }
                Inline::Note(blocks) => {
                    edit_inline_lists(blocks, &mut |inlines| self.insert_notes(inlines));
                }
                Inline::Cite(citations, text) => {
                    for citation in citations {
                        self.insert_notes(&mut citation.prefix);
                        self.insert_notes(&mut citation.suffix);
                    }
                    self.insert_notes(text);
                }
                inline => {
                    if let Some(inner) = children_mut(inline) {
                        self.insert_notes(inner);
                    }
                }
            }
        }
    }

    /// Name the headings once the title is known, which takes its own name.
    fn name_headings(&mut self, title: Option<&MetaValue>, blocks: &mut [Block]) {
        let options = self.extensions.identifiers;
        let mut registry = IdentifierRegistry::default();
        registry.register(
            IdentifierOptions {
                auto: true,
                ..options
            },
            match title {
                Some(MetaValue::Inlines(title)) => title,
                _ => &[],
            },
        );
        let names: Vec<String> = std::mem::take(&mut self.heading_names)
            .into_iter()
            .map(|name| match name {
                HeadingName::Given(name) => {
                    registry.reserve(&name);
                    name
                }
                HeadingName::Title(title) => registry.register(options, &title),
            })
            .collect();
        set_heading_names(blocks, &names);
    }

    /// Apply the settings in notes that are above this line.
    fn pass_notes(&mut self, line: &str) {
        let at = line.as_ptr() as usize;
        while self
            .note_settings
            .front()
            .is_some_and(|(place, _)| *place < at)
        {
            if let Some((_, setting)) = self.note_settings.pop_front() {
                self.settings(&setting);
            }
        }
    }

    /// The text before the first heading and the tree of headings.
    pub(super) fn sections(&mut self, lines: &[&str]) -> Result<Vec<Block>, FormatError> {
        let first = lines
            .iter()
            .position(|line| self.section_heading(line).is_some())
            .unwrap_or(lines.len());
        let mut blocks = self.blocks(&lines[..first])?;
        let mut at = first;
        while let Some((level, title)) = lines.get(at).and_then(|line| self.section_heading(line)) {
            self.pass_notes(title);
            let end = self.section_end(lines, at, level);
            let (title, taken) = self.whole_title(title, &lines[at..end]);
            let section = self.section(level, &title, &lines[at + taken..end])?;
            blocks.extend(section.unwrap_or_default());
            at = end;
        }
        Ok(blocks)
    }

    /// A heading with the text below it, or nothing if it is not exported.
    fn section(
        &mut self,
        level: usize,
        title: &str,
        lines: &[&str],
    ) -> Result<Option<Vec<Block>>, FormatError> {
        // A formula after a time stamp makes it the start of a paragraph.
        let is_text = lines
            .first()
            .is_some_and(|line| self.run_ons.end(line).is_some());
        let (properties, skipped) = if is_text {
            (Vec::new(), 0)
        } else {
            properties(lines)
        };
        let lines = &lines[skipped..];
        let is_comment = title == "COMMENT" || title.starts_with("COMMENT ");
        let head = self.heading(title, properties);
        let has_tag = |name: &str| head.tags.iter().any(|tag| tag == name);
        let is_exported = !has_tag("noexport");
        let is_archived = has_tag("ARCHIVE");
        if !is_exported || is_comment && !is_archived {
            self.read_hidden_text(lines)?;
            return Ok(is_exported.then(Vec::new));
        }
        let head_block = if level <= self.heading_levels || is_archived {
            let mut attr = head.attr;
            let options = self.extensions.identifiers;
            if options.auto {
                let place = self.heading_names.len().to_string();
                let given = std::mem::replace(&mut attr.identifier, place);
                self.heading_names.push(if given.is_empty() {
                    HeadingName::Title(head.name)
                } else {
                    HeadingName::Given(given)
                });
            }
            Block::Header(i64::try_from(level).unwrap_or(i64::MAX), attr, head.title)
        } else {
            Block::Para(head.title)
        };
        let mut blocks = vec![head_block];
        if is_archived {
            self.read_hidden_text(lines)?;
            return Ok(Some(blocks));
        }
        if level < self.heading_levels {
            blocks.extend(self.sections(lines)?);
            return Ok(Some(blocks));
        }
        // Headings below the deepest level become the items of one list.
        let first = lines
            .iter()
            .position(|line| self.section_heading(line).is_some())
            .unwrap_or(lines.len());
        blocks.extend(self.blocks(&lines[..first])?);
        let mut items = Vec::new();
        let mut at = first;
        while let Some((level, title)) = lines.get(at).and_then(|line| self.section_heading(line)) {
            self.pass_notes(title);
            let end = self.section_end(lines, at, level);
            let (title, taken) = self.whole_title(title, &lines[at..end]);
            items.extend(self.section(level, &title, &lines[at + taken..end])?);
            at = end;
        }
        if !items.is_empty() {
            blocks.push(Block::OrderedList(plain_list(), items));
        }
        Ok(Some(blocks))
    }

    /// Read text that is not shown. Its settings, its metadata and the warnings
    /// about its includes count all the same.
    fn read_hidden_text(&mut self, lines: &[&str]) -> Result<(), FormatError> {
        let names = self.heading_names.len();
        self.sections(lines)?;
        self.heading_names.truncate(names);
        self.affiliated = Affiliated::default();
        self.results = None;
        self.follows_list = false;
        self.starts_item = false;
        self.starts_part = false;
        Ok(())
    }

    fn heading(&mut self, title: &str, properties: Vec<(String, String)>) -> Heading {
        let mut ends_with_space = title.ends_with([' ', '\t']);
        let mut title = title.trim_end_matches([' ', '\t']);
        let mut tags: Vec<String> = Vec::new();
        let last = title.rsplit(char::is_whitespace).next().unwrap_or("");
        let mut start = title.len();
        if !crate::rst::is_uri(last) {
            while let Some(before) = title[..start].strip_suffix(':')
                && let Some((rest, tag)) = before.rsplit_once(':')
                && !tag.is_empty()
                && tag
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || "@%#_".contains(ch))
            {
                tags.push(tag.to_owned());
                start = rest.len() + 1;
            }
        }
        if !tags.is_empty() {
            tags.reverse();
            ends_with_space = title[..start - 1].ends_with(char::is_whitespace);
            let before = &title[..start - 1];
            title = before.trim_end();
            if title.ends_with("\\\\") {
                // The line end is a part of the line break.
                title = before;
            }
        }
        let mut contents = Vec::new();
        let (word, rest) = title.split_once(' ').unwrap_or((title, ""));
        let is_default = self.todo.is_empty() && self.done.is_empty();
        let state = if word == title && !ends_with_space {
            // Only a space after the word makes it a state.
            None
        } else if self.todo.iter().any(|name| name == word) || is_default && word == "TODO" {
            Some("todo")
        } else if self.done.iter().any(|name| name == word) || is_default && word == "DONE" {
            Some("done")
        } else {
            None
        };
        if let Some(state) = state {
            title = rest.trim_start();
            if self.show_todo {
                contents.push(Inline::Span(
                    class_attr(&[state, word]),
                    vec![Inline::Str(word.to_owned())],
                ));
                contents.push(Inline::Space);
            }
        }
        self.starts_part = false;
        let name = self.inlines(title, Opening::AtStart);
        contents.extend(name.iter().cloned());
        if self.show_tags {
            for (index, tag) in tags.iter().enumerate() {
                if index > 0 {
                    contents.push(Inline::Str("\u{a0}".into()));
                } else if !matches!(contents.last(), Some(Inline::LineBreak | Inline::Space)) {
                    contents.push(Inline::Space);
                }
                contents.push(Inline::Span(
                    Attr {
                        key_values: vec![("tag-name".into(), tag.clone())],
                        ..class_attr(&["tag"])
                    },
                    vec![Inline::SmallCaps(vec![Inline::Str(tag.clone())])],
                ));
            }
        }
        let mut attr = Attr::empty();
        for (key, value) in properties {
            match key.to_lowercase().as_str() {
                "custom_id" => attr.identifier = value,
                "class" => {
                    attr.classes = value.split_whitespace().map(str::to_owned).collect();
                }
                _ => attr.key_values.push((key.to_lowercase(), value)),
            }
        }
        Heading {
            title: contents,
            name,
            attr,
            tags,
        }
    }

    pub(super) fn blocks(&mut self, lines: &[&str]) -> Result<Vec<Block>, FormatError> {
        if self.depth == MAX_NESTING {
            return Err(FormatError::new("org", "block nesting exceeds 64 levels"));
        }
        self.depth += 1;
        let outer = std::mem::take(&mut self.affiliated);
        self.follows_list = false;
        let mut blocks = Vec::new();
        let mut at = 0;
        while at < lines.len() {
            // A heading ends the text around it, and what follows is lost.
            if heading(lines[at]).is_some()
                && !self.starts_item
                && !self.run_ons.contains(lines[at])
            {
                break;
            }
            at += self.element(&lines[at..], &mut blocks)?;
        }
        self.flush(&mut blocks);
        self.affiliated = outer;
        self.depth -= 1;
        Ok(blocks)
    }

    /// Keep keywords that nothing followed as raw Org.
    pub(super) fn flush(&mut self, out: &mut Vec<Block>) {
        for line in std::mem::take(&mut self.affiliated).source {
            out.push(Block::RawBlock("org".into(), line));
        }
    }

    /// Read one element and return how many lines it took.
    fn element(&mut self, lines: &[&str], out: &mut Vec<Block>) -> Result<usize, FormatError> {
        let line = lines[0];
        self.pass_notes(line);
        let starts_part = self.starts_part;
        let opening = self.take_opening(line);
        let text = line.trim();
        // Right after a list in an item Pandoc takes no table, nor a keyword
        // that describes one.
        if std::mem::take(&mut self.follows_list) && self.lists > 0 {
            if text.starts_with('|') {
                return Ok(self.text(lines, opening, out));
            }
            if is_affiliated(line)
                && lines
                    .iter()
                    .take(MAX_AFFILIATED)
                    .find(|line| !is_affiliated(line))
                    .is_some_and(|line| line.trim_start().starts_with('|'))
            {
                out.push(Block::RawBlock("org".into(), line.trim_start().to_owned()));
                return Ok(1);
            }
        }
        if std::mem::take(&mut self.starts_item) {
            self.results = None;
            return Ok(self.text(lines, opening, out));
        }
        if text.is_empty() {
            self.flush(out);
            return Ok(1);
        }
        if keyword(line).is_none_or(|(name, _)| name != "results") {
            self.results = None;
        }
        if let Some((name, arguments)) = block_start(line) {
            return self.greater_block(&name, arguments, lines, out);
        }
        if let Some((name, value)) = keyword(line) {
            if name == "results"
                && let Some(hides_results) = self.results.take()
            {
                let has_block = lines.get(1).is_some_and(|next| !next.trim().is_empty());
                return Ok(if hides_results && has_block {
                    1 + self.element(&lines[1..], &mut Vec::new())?
                } else {
                    1
                });
            }
            if name == "include" && self.include(value, out)? {
                return Ok(1);
            }
            self.settings(line);
            let (value, taken) = if is_inline_metadata(&name) {
                self.whole_title(value, lines)
            } else {
                (Cow::Borrowed(value), 1)
            };
            self.keyword(&name, &value, line, out);
            return Ok(taken);
        }
        if text.starts_with("#+") {
            self.flush(out);
            out.push(Block::RawBlock("org".into(), line.trim_start().to_owned()));
            return Ok(1);
        }
        if text.starts_with("# ") || text == "#" {
            self.flush(out);
            return Ok(1);
        }
        if text.starts_with('|') {
            return Ok(self.table(lines, out));
        }
        if let Some(start) = self.item_start(line) {
            self.flush(out);
            return self.list(start, lines, out);
        }
        if text.starts_with(": ") || text == ":" {
            self.flush(out);
            return Ok(fixed_width(lines, out));
        }
        if let Some(name) = drawer_start(line)
            && let Some(end) = self.drawer_end(lines)
        {
            self.flush(out);
            self.starts_part = true;
            let contents = self.chunk(&lines[1..end])?;
            self.starts_part = !is_hidden_drawer(name);
            if self.starts_part {
                out.push(Block::Div(
                    class_attr(&[&name.to_uppercase(), "drawer"]),
                    contents,
                ));
            }
            return Ok(end + 1);
        }
        if is_rule(line) {
            self.flush(out);
            out.push(Block::HorizontalRule);
            return Ok(1);
        }
        if let Some(taken) = self.latex_environment(lines, out) {
            self.starts_part = starts_part;
            return Ok(taken);
        }
        Ok(self.text(lines, opening, out))
    }

    /// Read the paragraph at the top and return how many lines it took.
    fn text(&mut self, lines: &[&str], opening: Opening, out: &mut Vec<Block>) -> usize {
        let count = match self.run_ons.end(lines[0]) {
            Some(end) => lines
                .iter()
                .take_while(|line| address(Some(line)) <= end)
                .count(),
            None => self.paragraph_length(lines, 1, |_| false),
        };
        self.paragraph(&lines[..count], opening, lines.get(count), out);
        let list_follows = lines
            .get(count)
            .is_some_and(|line| self.item_start(line).is_some());
        if self.items > 0
            && list_follows
            && let Some(last) = out.last_mut()
        {
            tighten(std::slice::from_mut(last));
        }
        count
    }

    /// How many lines the paragraph at the top has, which takes the first
    /// `taken` ones in any case and stops before a line that `is_apart`.
    pub(super) fn paragraph_length(
        &self,
        lines: &[&str],
        taken: usize,
        is_apart: impl Fn(usize) -> bool,
    ) -> usize {
        lines
            .iter()
            .enumerate()
            .skip(taken)
            .position(|(index, line)| {
                if is_apart(index) {
                    return true;
                }
                // A line break takes in the line ending, whatever follows.
                if lines[index - 1].trim_end().ends_with("\\\\") {
                    return line.trim().is_empty()
                        && lines.get(index + 1).is_none_or(|next| {
                            is_apart(index + 1)
                                || self.interrupts(next)
                                || starts_raw_environment(next)
                        });
                }
                self.interrupts(line) || starts_raw_environment(line)
            })
            .map_or(lines.len(), |after| after + taken)
    }

    /// A paragraph with the line below it.
    fn paragraph(
        &mut self,
        lines: &[&str],
        opening: Opening,
        below: Option<&&str>,
        out: &mut Vec<Block>,
    ) {
        let mut source = String::new();
        let goes_on = self.run_ons.end(lines[0]).is_some();
        let mut elements = HashSet::new();
        // The characters of the lines before, and where those end in the source.
        let (mut length, mut counted) = (0, 0);
        for (index, line) in lines.iter().enumerate() {
            length += source[counted..].chars().count();
            counted = source.len();
            if index > 0 && goes_on && self.interrupts(line) {
                elements.insert(length - 1);
            }
            if index == 0 {
                source.push_str(match line.strip_prefix(' ') {
                    Some(line) => line.trim_start_matches([' ', '\t']),
                    None => line,
                });
            } else {
                // Verbatim text over a line end keeps this indentation.
                source.extend(std::iter::repeat_n(' ', self.lost_indentation(line)));
                source.push_str(line);
            }
            source.push('\n');
        }
        let below = below.copied();
        // The text of a section is read without the heading of the next one. An
        // item is a text of its own, which nothing outside of it goes on.
        let line_below = below.or_else(|| {
            let last = lines
                .last()
                .filter(|_| self.items == 0 && self.lists == 0)?;
            let heading = self.headings_below.get(&end_address(last))?;
            Some(heading.as_str())
        });
        let contents = inlines::parse_above(
            &source,
            line_below,
            elements,
            opening,
            self.extensions,
            &self.context(),
        );
        if let [Inline::Image(..)] = contents.as_slice() {
            let affiliated = std::mem::take(&mut self.affiliated);
            let attributes = affiliated.attributes;
            if !affiliated.caption.is_empty() {
                let attr = Attr {
                    identifier: affiliated.name,
                    key_values: attributes,
                    ..Attr::empty()
                };
                let caption = Caption {
                    short: None,
                    long: vec![Block::Plain(self.caption(&affiliated.caption))],
                };
                out.push(Block::Figure(attr, caption, vec![Block::Plain(contents)]));
                return;
            }
            let mut contents = contents;
            if let Some(Inline::Image(attr, _, _)) = contents.first_mut() {
                attr.identifier = affiliated.name;
                attr.key_values = attributes;
            }
            out.push(Block::Para(contents));
            return;
        }
        self.flush(out);
        match contents.last() {
            None => {}
            Some(Inline::LineBreak) if below.is_none() => out.push(Block::Plain(contents)),
            Some(_) => out.push(Block::Para(contents)),
        }
    }

    fn keyword(&mut self, name: &str, value: &str, line: &str, out: &mut Vec<Block>) {
        if self.meta(name, value, line) {
            self.flush(out);
            return;
        }
        match name {
            "name" | "label" => self.affiliated.name = value.to_owned(),
            "caption" => self.affiliated.caption.push(value.to_owned()),
            "attr_html" => self.affiliated.attributes.extend(arguments(value)),
            "html" | "latex" => {
                self.flush(out);
                // The spaces at the end of the line count here.
                let value = line.split_once(':').map_or(value, |(_, value)| value);
                out.push(Block::RawBlock(
                    name.to_owned(),
                    value.trim_start().to_owned(),
                ));
                return;
            }
            _ if name.starts_with("attr_") => {}
            _ => {
                self.flush(out);
                out.push(Block::RawBlock("org".into(), line.trim_start().to_owned()));
                return;
            }
        }
        self.affiliated.source.push(line.trim_start().to_owned());
    }

    /// The last line of the environment at the top. One that is a formula is a
    /// part of a paragraph instead.
    pub(super) fn environment(&mut self, lines: &[&str]) -> Option<usize> {
        let (name, _) = lines[0]
            .trim_start()
            .strip_prefix("\\begin{")?
            .split_once('}')?;
        if crate::texmath::is_math_environment(name) {
            return None;
        }
        let closing = format!("\\end{{{name}}}");
        let key = (closing.clone(), lines.last()?.as_ptr() as usize);
        if self.unclosed.contains(&key) {
            return None;
        }
        let Some(end) = lines
            .iter()
            .position(|line| line.trim_end().ends_with(&closing))
        else {
            self.unclosed.insert(key);
            return None;
        };
        Some(end)
    }

    fn latex_environment(&mut self, lines: &[&str], out: &mut Vec<Block>) -> Option<usize> {
        let end = self.environment(lines)?;
        self.flush(out);
        let source = lines[..=end].join("\n").trim_start().to_owned();
        out.push(Block::RawBlock("latex".into(), source + "\n"));
        Some(end + 1)
    }

    fn greater_block(
        &mut self,
        name: &str,
        arguments_: &str,
        lines: &[&str],
        out: &mut Vec<Block>,
    ) -> Result<usize, FormatError> {
        let closing = format!("#+end_{name}");
        let end = self.closing_line(lines, &closing);
        let is_misread = name == "example" && !arguments_.is_empty();
        let Some(end) = end.filter(|_| !is_misread) else {
            self.flush(out);
            out.push(Block::RawBlock(
                "org".into(),
                lines[0].trim_start().to_owned(),
            ));
            return Ok(1);
        };
        let dedented = self.block_contents(&lines[1..end]);
        self.starts_part = true;
        let contents = &dedented;
        let affiliated = std::mem::take(&mut self.affiliated);
        let raw = |format: &str| Block::RawBlock(format.to_owned(), literal(contents));
        let spelled = lines[0]
            .trim_start()
            .get("#+begin_".len()..)
            .and_then(|rest| rest.get(..name.len()))
            .unwrap_or(name);
        match name {
            "comment" => {}
            "src" => {
                let shows_results = arguments(arguments_).iter().any(|(key, value)| {
                    key == "exports" && matches!(value.as_str(), "both" | "results")
                });
                self.results = Some(!shows_results);
                if let Some(block) = source_block(arguments_, &affiliated.name, contents) {
                    out.push(self.captioned(&affiliated, block));
                }
            }
            "example" => {
                let attr = Attr {
                    identifier: affiliated.name,
                    ..Attr::empty()
                };
                out.push(Block::CodeBlock(attr, literal(contents)));
            }
            "export" => {
                let format = arguments_.split_whitespace().next().unwrap_or("");
                out.push(raw(&format.to_lowercase()));
            }
            "html" | "latex" | "ascii" | "beamer" => out.push(raw(name)),
            "quote" => out.push(Block::BlockQuote(self.chunk(contents)?)),
            "verse" => {
                let count = contents.len();
                let verses = contents.iter().enumerate().map(|(index, line)| {
                    let text = line.trim_start_matches(' ');
                    let indent = "\u{a0}".repeat(line.len() - text.len());
                    let ending = if index + 1 < count { "\n" } else { "" };
                    let mut verse = self.inlines(&format!("{text}{ending}"), Opening::Anywhere);
                    match verse.first_mut() {
                        Some(Inline::Str(first)) => first.insert_str(0, &indent),
                        Some(_) if !indent.is_empty() => verse.insert(0, Inline::Str(indent)),
                        _ => {}
                    }
                    verse
                });
                out.push(Block::LineBlock(verses.collect()));
            }
            "abstract" if spelled == name => {
                let contents = self.chunk(contents)?;
                self.keep_metadata("abstract", MetaValue::Blocks(contents), lines[0]);
            }
            _ => {
                let mut inner = self.chunk(contents)?;
                let mut class = spelled;
                if matches!(name, "note" | "warning" | "tip" | "caution" | "important") {
                    let title = name[..1].to_uppercase() + &name[1..];
                    let title = vec![Block::Para(vec![Inline::Str(title)])];
                    inner.insert(0, Block::Div(class_attr(&["title"]), title));
                    class = name;
                }
                let attr = Attr {
                    identifier: affiliated.name,
                    key_values: arguments(arguments_),
                    ..class_attr(&[class])
                };
                out.push(Block::Div(attr, inner));
            }
        }
        self.starts_part = false;
        Ok(end + 1)
    }

    /// The lines of a delimited block without the indentation they share.
    pub(super) fn block_contents<'a>(&mut self, lines: &[&'a str]) -> Vec<&'a str> {
        let dedented = dedent(lines);
        for line in &dedented {
            self.lost_indentation.remove(&(line.as_ptr() as usize));
        }
        dedented
    }

    fn captioned(&mut self, affiliated: &Affiliated, block: Block) -> Block {
        if affiliated.caption.is_empty() {
            return block;
        }
        let caption = self.caption(&affiliated.caption);
        Block::Div(
            class_attr(&["captioned-content"]),
            vec![
                Block::Div(class_attr(&["caption"]), vec![Block::Plain(caption)]),
                block,
            ],
        )
    }

    pub(super) fn item_start(&self, line: &str) -> Option<ItemStart> {
        ItemStart::of(line, self.extensions)
    }

    /// Whether the line ends a paragraph above it.
    pub(super) fn interrupts(&self, line: &str) -> bool {
        self.apart.contains(&(line.as_ptr() as usize)) || starts_element(line, self.extensions)
    }
    /// The spaces that a list item took off this line and Pandoc leaves there.
    fn lost_indentation(&self, line: &str) -> usize {
        let lost = self.lost_indentation.get(&(line.as_ptr() as usize));
        lost.copied().unwrap_or(0)
    }

    /// Remember what an item takes off its lines and Pandoc does not. `body` has
    /// them without their indentation.
    pub(super) fn keep_lost_indentation(
        &mut self,
        lines: &[&str],
        body: &[&str],
        item: &ItemStart,
        blocks: &[Range<usize>],
    ) {
        // Pandoc takes off only one column more than the marker's.
        let marker = item.indent + self.lost_indentation(lines[0]) + 1;
        let mut blocks = blocks.iter().peekable();
        for (index, (line, text)) in lines.iter().zip(body).enumerate().skip(1) {
            while blocks.next_if(|block| block.end <= index).is_some() {}
            // It leaves blocks as they are.
            let is_block = blocks.peek().is_some_and(|block| block.contains(&index));
            let marker = if is_block { 0 } else { marker };
            let taken = line.len() - text.len() + self.lost_indentation(line);
            self.lost_indentation
                .insert(text.as_ptr() as usize, taken.saturating_sub(marker));
        }
    }

    /// Whether a paragraph starts beside the marker although its text looks
    /// like another element.
    pub(super) fn is_item_text(&self, text: &str) -> bool {
        !text.is_empty() && self.interrupts(text) && heading(text).is_none()
    }

    /// How many lines belong to the item at the top, and which of them are
    /// delimited blocks. The contents of these need no indentation, and in a
    /// nested list they can start below the marker.
    pub(super) fn item_length(
        &mut self,
        lines: &[&str],
        indent: usize,
    ) -> (usize, Vec<Range<usize>>) {
        let mut blocks = Vec::new();
        let mut index = 1;
        while index < lines.len() {
            let line = lines[index];
            if line.trim().is_empty() {
                index += 1;
                // Two blank lines end an item that has only its first line.
                if index == 3 && lines[1].trim().is_empty() {
                    return (2, blocks);
                }
                continue;
            }
            let own = leading_spaces(line);
            let may_be_block = own > indent || self.lists > 0 && own == indent;
            let block = may_be_block
                .then(|| self.delimited_block(&lines[index..]))
                .flatten();
            if let Some(length) = block {
                blocks.push(index..index + length);
                index += length;
                continue;
            }
            if own <= indent {
                return (index, blocks);
            }
            index += 1;
        }
        (lines.len(), blocks)
    }

    /// The length of the delimited block at the top, with the keywords that
    /// describe it.
    fn delimited_block(&mut self, lines: &[&str]) -> Option<usize> {
        let start = lines
            .iter()
            .take(MAX_AFFILIATED)
            .position(|line| block_start(line).is_some() || !is_affiliated(line))?;
        block_start(lines[start])?;
        Some(start + self.part_length(lines[start], &lines[start..])?)
    }

    fn list(
        &mut self,
        first: ItemStart,
        lines: &[&str],
        out: &mut Vec<Block>,
    ) -> Result<usize, FormatError> {
        let definitions = first.starts_definitions(lines[0]);
        let mut items: Vec<(Vec<Inline>, Vec<Block>)> = Vec::new();
        let mut start = 1;
        let mut loose = false;
        let mut at = 0;
        while at < lines.len() {
            let same = self
                .item_start(lines[at])
                .filter(|item| item.continues(&first, lines[at], definitions));
            let Some(item) = same else { break };
            let (length, blocks) = self.item_length(&lines[at..], item.indent);
            let end = at + length;
            let marker_line = lines[at];
            let (number, mut text) = item.counted_text(marker_line);
            if at == 0 {
                start = number.unwrap_or(start);
            }
            let mut term = Vec::new();
            if definitions {
                let (label, rest) = text.split_once(" ::").unwrap_or((text, ""));
                term = self.inlines(label.trim(), Opening::Anywhere);
                text = rest.trim_start();
            } else if self.extensions.task_lists {
                for (mark, sign) in [("[ ]", "☐ "), ("[X]", "☒ "), ("[-]", "☐ ")] {
                    if term.is_empty()
                        && let Some(rest) = text.strip_prefix(mark)
                    {
                        term.push(Inline::Str(sign.trim_end().to_owned()));
                        term.push(Inline::Space);
                        text = rest.trim_start();
                    }
                }
            }
            let mut body = vec![text];
            let holds_list = definitions && self.item_start(text).is_some();
            body.extend(item_lines(&lines[at..end], &item, &blocks, holds_list));
            self.keep_lost_indentation(&lines[at..end], &body, &item, &blocks);
            let trailing = body
                .iter()
                .skip(1)
                .rev()
                .take_while(|line| line.trim().is_empty())
                .count();
            let kept = body.len() - trailing;
            let more = lines.get(end).is_some_and(|line| {
                self.item_start(line).is_some_and(|item| {
                    item.indent == first.indent && item.ordered == first.ordered
                })
            });
            if definitions {
                // Each definition is loose or tight by itself.
                loose = false;
            }
            loose |= trailing > 0 && more && !text.is_empty();
            self.items += usize::from(!definitions);
            self.lists += 1;
            // A check box is a part of the text, so that is no other element.
            let has_box = !definitions && !term.is_empty();
            self.starts_item =
                !definitions && (has_box && !text.is_empty() || self.is_item_text(text));
            self.starts_part = !has_box;
            let contents = self.chunk(&body[..kept]);
            self.lists -= 1;
            self.items -= usize::from(!definitions);
            let mut contents = contents?;
            // A setting or a comment after the text ends it as a blank line does.
            let ends_with_setting = kept > 1
                && is_hidden(body[kept - 1])
                && !self.run_ons.contains(body[kept - 1])
                && matches!(contents.last(), Some(Block::Para(_)));
            loose |= ends_with_setting && more;
            // Text right before the next item is not a paragraph, nor is that of
            // a definition right before anything else. A heading is not among
            // these lines, and a note is an empty one.
            let is_followed = end < lines.len()
                || self.depth == self.text_depth + 1 && address(lines.last()) != self.last_line;
            let is_before_note = self.note_places.contains(&address(lines.get(at + kept)));
            // Another list ends this one also below an empty line.
            let is_before_list = lines.get(end).is_some_and(|line| {
                let next = self.item_start(line);
                next.is_some_and(|item| !item.continues(&first, line, definitions))
            });
            if (trailing == 0 && (more || definitions && is_followed)
                || definitions && (is_before_note || is_before_list && contents.len() == 1))
                && !ends_with_setting
                && let Some(last) = contents.last_mut()
            {
                tighten(std::slice::from_mut(last));
            }
            loose |= contents.iter().skip(1).any(|block| !is_list(block))
                || body[..kept]
                    .windows(2)
                    .skip(usize::from(text.is_empty()))
                    .any(|pair| {
                        pair[0].trim().is_empty()
                            && !pair[1].trim().is_empty()
                            && !pair[1].starts_with(' ')
                    });
            if !definitions && !term.is_empty() {
                match contents.first_mut() {
                    Some(Block::Para(inlines) | Block::Plain(inlines)) => {
                        term.append(inlines);
                        *inlines = std::mem::take(&mut term);
                    }
                    Some(block) if !is_list(block) => {
                        contents.insert(0, Block::Para(std::mem::take(&mut term)));
                    }
                    _ => contents.insert(0, Block::Plain(std::mem::take(&mut term))),
                }
            }
            if definitions && !loose && !contents.iter().any(is_list) {
                tighten(&mut contents);
            }
            items.push((term, contents));
            at = end;
        }
        if !definitions {
            compact(&mut items);
        }
        out.push(if definitions {
            let items = items.into_iter();
            Block::DefinitionList(items.map(|(term, body)| (term, vec![body])).collect())
        } else {
            let contents = items.into_iter().map(|(_, contents)| contents).collect();
            if first.ordered {
                let attributes = if self.extensions.fancy_lists {
                    ListAttributes {
                        start,
                        style: first.style,
                        delimiter: first.delimiter,
                    }
                } else {
                    ListAttributes {
                        start,
                        ..plain_list()
                    }
                };
                Block::OrderedList(attributes, contents)
            } else {
                Block::BulletList(contents)
            }
        });
        self.follows_list = true;
        self.starts_part = true;
        Ok(at.max(1))
    }

    fn table(&mut self, lines: &[&str], out: &mut Vec<Block>) -> usize {
        let count = lines
            .iter()
            .position(|line| !line.trim_start().starts_with('|') && !self.run_ons.contains(line))
            .unwrap_or(lines.len());
        let affiliated = std::mem::take(&mut self.affiliated);
        let mut columns: Vec<(Alignment, Option<f64>)> = Vec::new();
        let mut head = Vec::new();
        let mut rows: Vec<Vec<Vec<Inline>>> = Vec::new();
        for (index, line) in lines[..count].iter().enumerate() {
            if self.run_ons.contains(line) {
                continue;
            }
            let below = lines[index + 1..count]
                .iter()
                .take_while(|line| self.run_ons.contains(line))
                .count();
            if below > 0 {
                let row = lines[index..=index + below].join("\n");
                rows.push(inlines::cells(&row, self.extensions, &self.context()));
                continue;
            }
            let line = line.trim_start();
            if line.starts_with("|-") || line.starts_with("+-") {
                if head.is_empty() && rows.len() == 1 {
                    head = std::mem::take(&mut rows);
                }
                continue;
            }
            if columns.is_empty()
                && let Some(specs) = column_cookies(&split_row(line))
            {
                columns = specs;
                continue;
            }
            rows.push(inlines::cells(line, self.extensions, &self.context()));
        }
        let width = head
            .iter()
            .chain(&rows)
            .next()
            .map_or(columns.len(), Vec::len);
        columns.resize(width, (Alignment::Default, None));
        let total: f64 = columns.iter().map(|(_, width)| width.unwrap_or(1.0)).sum();
        let row = |cells: Vec<Vec<Inline>>| {
            let mut cells: Vec<Cell> = cells
                .into_iter()
                .take(width)
                .map(|contents| Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: 1,
                    column_span: 1,
                    blocks: if contents.is_empty() {
                        Vec::new()
                    } else {
                        vec![Block::Plain(contents)]
                    },
                })
                .collect();
            let filled = crate::table_fill::row_width(cells.len(), width);
            cells.resize_with(filled, || Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: Vec::new(),
            });
            Row {
                attr: Attr::empty(),
                cells,
            }
        };
        let caption = if affiliated.caption.is_empty() {
            Vec::new()
        } else {
            vec![Block::Plain(self.caption(&affiliated.caption))]
        };
        out.push(Block::Table(Box::new(Table {
            attr: Attr {
                identifier: affiliated.name,
                ..Attr::empty()
            },
            caption: Caption {
                short: None,
                long: caption,
            },
            columns: columns
                .into_iter()
                .map(|(alignment, width)| ColumnSpec {
                    alignment,
                    width: width.map(|width| width / total),
                })
                .collect(),
            head: TableHead {
                attr: Attr::empty(),
                rows: head.into_iter().map(row).collect(),
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: rows.into_iter().map(row).collect(),
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        })));
        count
    }
}

pub(super) fn tighten(blocks: &mut [Block]) {
    for block in blocks {
        if let Block::Para(inlines) = block {
            *block = Block::Plain(std::mem::take(inlines));
        }
    }
}

/// A list without paragraphs, or with one only at its very end, is tight;
/// in any other list all text becomes paragraphs.
fn compact(items: &mut [(Vec<Inline>, Vec<Block>)]) {
    let paragraphs = items
        .iter()
        .flat_map(|(_, contents)| contents)
        .filter(|block| matches!(block, Block::Para(_)))
        .count();
    let last = items
        .last_mut()
        .and_then(|(_, contents)| contents.last_mut());
    match last {
        Some(last @ Block::Para(_)) if paragraphs == 1 => tighten(std::slice::from_mut(last)),
        _ if paragraphs == 0 => {}
        _ => {
            for block in items.iter_mut().flat_map(|(_, contents)| contents) {
                if let Block::Plain(inlines) = block {
                    *block = Block::Para(std::mem::take(inlines));
                }
            }
        }
    }
}

fn is_list(block: &Block) -> bool {
    matches!(
        block,
        Block::BulletList(_) | Block::OrderedList(..) | Block::DefinitionList(_)
    )
}

/// Notes defined where they are used, as `[fn:name: text]`.
fn inline_notes<'a>(lines: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    let mut found = Vec::new();
    for line in lines {
        // Many notes can end at the same bracket, or at none.
        let mut close = 0;
        for (start, _) in line.match_indices("[fn:") {
            let start = start + "[fn:".len();
            let Some((name, _)) = line[start..].split_once(':') else {
                break;
            };
            if name.is_empty() || name.contains([']', ' ']) {
                continue;
            }
            let text = start + name.len() + 1;
            if close < text {
                match line[text..].find(']') {
                    Some(length) => close = text + length,
                    None => break,
                }
            }
            found.push((name, line[text..close].trim()));
        }
    }
    found
}

/// Set the names of headings that have only their place in the list of names.
fn set_heading_names(blocks: &mut [Block], names: &[String]) {
    fn in_inlines(inlines: &mut [Inline], names: &[String]) {
        for inline in inlines {
            if let Inline::Note(blocks) = inline {
                set_heading_names(blocks, names);
            } else if let Some(inner) = children_mut(inline) {
                in_inlines(inner, names);
            }
        }
    }
    fn in_blocks(blocks: &mut [Block], names: &[String]) {
        for block in blocks {
            match block {
                Block::Header(_, attr, _) => {
                    let place = attr.identifier.parse::<usize>().ok();
                    if let Some(name) = place.and_then(|place| names.get(place)) {
                        attr.identifier.clone_from(name);
                    }
                }
                Block::BlockQuote(inner) | Block::Div(_, inner) => in_blocks(inner, names),
                Block::BulletList(items) | Block::OrderedList(_, items) => {
                    items.iter_mut().for_each(|item| in_blocks(item, names));
                }
                Block::DefinitionList(items) => items
                    .iter_mut()
                    .flat_map(|(_, definitions)| definitions)
                    .for_each(|definition| in_blocks(definition, names)),
                _ => {}
            }
        }
    }
    in_blocks(blocks, names);
    edit_inline_lists(blocks, &mut |inlines| in_inlines(inlines, names));
}

/// The properties of the file, which only comments may come before. One line
/// that is no property makes all of them void.
fn file_properties(lines: &[&str]) -> Option<Vec<(String, MetaValue)>> {
    let mut lines = lines.iter().map(|line| line.trim_start());
    let start = lines.find(|line| !line.starts_with("# ") && line.trim() != "#")?;
    if !start.trim().eq_ignore_ascii_case(":properties:") {
        return None;
    }
    let mut found = Vec::new();
    for line in lines {
        if line.trim().eq_ignore_ascii_case(":end:") {
            return Some(found);
        }
        let (name, value) = line.strip_prefix(':')?.split_once(char::is_whitespace)?;
        let name = name.strip_suffix(':').filter(|name| !name.is_empty())?;
        let value = MetaValue::String(value.trim().to_owned());
        found.push((name.to_lowercase(), value));
    }
    None
}

/// The property drawer and planning lines right below a heading.
fn properties(lines: &[&str]) -> (Vec<(String, String)>, usize) {
    let mut at = lines
        .iter()
        .take_while(|line| {
            ["SCHEDULED:", "DEADLINE:", "CLOSED:"]
                .iter()
                .any(|name| line.trim_start().starts_with(name))
        })
        .count();
    let mut found = Vec::new();
    let opens = lines
        .get(at)
        .is_some_and(|line| line.trim().eq_ignore_ascii_case(":properties:"));
    let end = lines
        .iter()
        .position(|line| line.trim().eq_ignore_ascii_case(":end:"));
    if let (true, Some(end)) = (opens, end) {
        for line in &lines[at + 1..end] {
            if let Some((key, value)) = line
                .trim()
                .strip_prefix(':')
                .and_then(|line| line.split_once(':'))
            {
                found.push((key.to_owned(), value.trim().to_owned()));
            }
        }
        at = end + 1;
    }
    (found, at)
}

/// The lines that end delimited blocks, the first one last.
struct BlockEnds(HashMap<String, Vec<usize>>);

impl BlockEnds {
    fn new(lines: &[&str]) -> Self {
        let mut ends: HashMap<String, Vec<usize>> = HashMap::new();
        for (at, line) in lines.iter().enumerate().rev() {
            let text = line.trim();
            if let Some(name) = text
                .get(..6)
                .filter(|start| start.eq_ignore_ascii_case("#+end_"))
                .map(|start| text[start.len()..].to_lowercase())
            {
                ends.entry(name).or_default().push(at);
            }
        }
        Self(ends)
    }

    /// The end of the block that starts at `at`. Must be asked in order.
    fn after(&mut self, name: &str, at: usize) -> Option<usize> {
        let ends = self.0.get_mut(name)?;
        while ends.last().is_some_and(|end| *end <= at) {
            ends.pop();
        }
        ends.pop()
    }
}

/// The lines without the contents of blocks that hold no Org elements.
pub(super) fn outside_literal_blocks<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let mut ends = BlockEnds::new(lines);
    let mut outside = Vec::with_capacity(lines.len());
    let mut at = 0;
    while at < lines.len() {
        outside.push(lines[at]);
        let end = block_start(lines[at])
            .filter(|(name, _)| {
                matches!(
                    name.as_str(),
                    "src" | "example" | "export" | "verse" | "comment"
                )
            })
            .and_then(|(name, _)| ends.after(&name, at));
        at = end.unwrap_or(at + 1);
    }
    outside
}

/// The lines of an item below its first one, without their indentation. If a
/// list starts beside the term of a definition, which `holds_list` tells, they
/// belong to its item and stay further right than its marker.
pub(super) fn item_lines<'a>(
    lines: &[&'a str],
    item: &ItemStart,
    blocks: &[Range<usize>],
    holds_list: bool,
) -> Vec<&'a str> {
    let rest = &lines[1..];
    // Of a block only the first line tells, unless it is below the marker.
    let mut in_block = vec![false; lines.len()];
    for block in blocks {
        in_block[block.start + 1..block.end].fill(true);
    }
    let indent = rest
        .iter()
        .zip(&in_block[1..])
        .filter(|(line, in_block)| !line.trim().is_empty() && !**in_block)
        .map(|(line, _)| leading_spaces(line))
        .filter(|own| *own > item.indent)
        .min()
        .unwrap_or(0);
    // A star needs a space before it to stay a list marker, and the lines
    // beside it too, to stay on its level.
    let is_star = |line: &&str| {
        let text = &line[leading_spaces(line)..];
        leading_spaces(line) == indent
            && (heading(text).is_some() || indent > item.indent + 1 && text.trim_end() == "*")
    };
    let indent = if holds_list || rest.iter().any(is_star) {
        indent.saturating_sub(1)
    } else {
        indent
    };
    // Blocks with contents further left keep what these are apart.
    let mut is_ragged = vec![false; lines.len()];
    for block in blocks {
        let contents = &lines[block.clone()];
        if contents
            .iter()
            .any(|line| !line.trim().is_empty() && leading_spaces(line) < indent)
        {
            is_ragged[block.clone()].fill(true);
        }
    }
    let mut in_latex_environment = false;
    rest.iter()
        .zip(&is_ragged[1..])
        .map(|(line, is_ragged)| {
            let own = leading_spaces(line);
            let strip = if in_latex_environment {
                1
            } else if *is_ragged {
                0
            } else {
                indent.min(own)
            };
            let text = line.get(strip..).unwrap_or(&line[line.len()..]);
            let trimmed = line.trim_start();
            if trimmed.starts_with("\\end{") {
                in_latex_environment = false;
            } else if trimmed.starts_with("\\begin{") {
                in_latex_environment = true;
            }
            text
        })
        .collect()
}

/// Whether the line is empty or starts something else than a paragraph.
pub(super) fn starts_element(line: &str, extensions: Extensions) -> bool {
    line.trim().is_empty()
        || heading(line).is_some()
        || ItemStart::of(line, extensions).is_some()
        || is_rule(line)
        || line.trim_start().starts_with('|')
        || line.trim_start().starts_with(": ")
        || line.trim() == ":"
        || line.trim_start().starts_with("#+")
        || line.trim_start().starts_with("# ")
        || line.trim() == "#"
        || drawer_start(line).is_some()
}

/// Whether the line starts an environment that is no formula, which ends a
/// paragraph.
pub(super) fn starts_raw_environment(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("\\begin{")
        .is_some_and(|rest| {
            rest.split_once('}')
                .is_none_or(|(name, _)| !crate::texmath::is_math_environment(name))
        })
}

/// Whether a drawer with this name is left out.
pub(super) fn is_hidden_drawer(name: &str) -> bool {
    matches!(name.to_uppercase().as_str(), "LOGBOOK" | "PROPERTIES")
}

/// Whether the text of a block with this name is not split into elements.
pub(super) fn is_unread(name: &str) -> bool {
    matches!(
        name,
        "src" | "example" | "export" | "verse" | "comment" | "html" | "latex" | "ascii" | "beamer"
    )
}

fn leading_spaces(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// Whether the line only sets something or is a comment.
fn is_hidden(line: &str) -> bool {
    let text = line.trim();
    text.starts_with("# ")
        || text == "#"
        || block_start(line).is_none() && text.starts_with("#+") && keyword(line).is_some()
}

fn fixed_width(lines: &[&str], out: &mut Vec<Block>) -> usize {
    let mut code = String::new();
    let mut count = 0;
    for line in lines {
        let Some(text) = line
            .trim_start()
            .strip_prefix(':')
            .filter(|text| text.is_empty() || text.starts_with(' '))
        else {
            break;
        };
        code.push_str(text.strip_prefix(' ').unwrap_or(text));
        code.push('\n');
        count += 1;
    }
    out.push(Block::CodeBlock(Attr::empty(), code));
    count
}

/// The lines without the indentation they share.
pub(super) fn dedent<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start_matches([' ', '\t']).len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|line| &line[indent.min(line.len())..])
        .collect()
}

/// Block contents without the quoting commas of Org.
pub(super) fn literal(lines: &[&str]) -> String {
    let mut out = String::new();
    for line in lines {
        let text = line.trim_start();
        let bare = text.trim_start_matches(',');
        let quoted = text.starts_with(',') && (bare.starts_with('*') || bare.starts_with("#+"));
        if quoted {
            out.push_str(&line[..line.len() - text.len()]);
            out.push_str(&text[1..]);
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// `:key value` pairs.
fn arguments(source: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for word in source.split_whitespace() {
        if let Some(key) = word.strip_prefix(':').filter(|key| !key.is_empty()) {
            found.push((key.to_owned(), String::new()));
        } else if let Some((_, value)) = found.last_mut() {
            if !value.is_empty() {
                value.push(' ');
            }
            value.push_str(word);
        }
    }
    found
}

/// The attributes of code in `language` with `:key value` settings.
pub(super) fn source_attr(language: &str, settings: &str) -> Attr {
    if let Some(kernel) = language.strip_prefix("jupyter-") {
        return Attr {
            classes: vec![kernel.to_owned(), "code".to_owned()],
            key_values: arguments(settings),
            ..Attr::empty()
        };
    }
    let translated = source_language(language);
    let mut key_values = arguments(settings);
    if translated != language {
        key_values.insert(0, ("org-language".into(), language.to_owned()));
    }
    Attr {
        classes: vec![translated],
        key_values,
        ..Attr::empty()
    }
}

fn source_block(source: &str, name: &str, contents: &[&str]) -> Option<Block> {
    let (language, rest) = source
        .split_once(char::is_whitespace)
        .unwrap_or((source, ""));
    let key_values = arguments(rest);
    let exports = key_values
        .iter()
        .find(|(key, _)| key == "exports")
        .map(|(_, value)| value.as_str());
    if matches!(exports, Some("none" | "results")) {
        return None;
    }
    let mut attr = Attr {
        identifier: name.to_owned(),
        ..Attr::empty()
    };
    // Pandoc 3.14 drops the attributes when switches such as `-n` are given.
    // A bare `-n` is the exception.
    let numbered = rest
        .trim_start()
        .strip_prefix("-n")
        .filter(|rest| rest.is_empty() || rest.trim_start().starts_with(':'));
    if !language.is_empty() && (numbered.is_some() || !rest.trim_start().starts_with(['-', '+'])) {
        let mut described = source_attr(language, numbered.unwrap_or(rest));
        if numbered.is_some() {
            described.classes.push("numberLines".to_owned());
            let from = described
                .key_values
                .iter()
                .take_while(|(key, _)| key == "org-language")
                .count();
            described
                .key_values
                .insert(from, ("startFrom".to_owned(), String::new()));
        }
        attr.classes = described.classes;
        attr.key_values = described.key_values;
    }
    Some(Block::CodeBlock(attr, literal(contents)))
}

fn split_row(line: &str) -> Vec<String> {
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    line.split('|').map(|cell| cell.trim().to_owned()).collect()
}

/// `<l>`, `<r10>` and `<10>` cells that set alignment and width.
fn column_cookies(cells: &[String]) -> Option<Vec<(Alignment, Option<f64>)>> {
    let mut found = false;
    let mut specs = Vec::new();
    for cell in cells {
        if cell.is_empty() {
            specs.push((Alignment::Default, None));
            continue;
        }
        let cookie = cell.strip_prefix('<')?.strip_suffix('>')?;
        let (alignment, digits) = match cookie.chars().next()? {
            'l' => (Alignment::Left, &cookie[1..]),
            'r' => (Alignment::Right, &cookie[1..]),
            'c' => (Alignment::Center, &cookie[1..]),
            _ => (Alignment::Default, cookie),
        };
        let width = if digits.is_empty() {
            None
        } else {
            Some(digits.parse().ok()?)
        };
        found = true;
        specs.push((alignment, width));
    }
    found.then_some(specs)
}

fn collect_anchors(blocks: &[Block], anchors: &mut HashSet<String>) {
    for block in blocks {
        match block {
            // The name of a heading is none.
            Block::CodeBlock(attr, _) => {
                anchors.insert(attr.identifier.clone());
            }
            Block::Figure(attr, _, _) => {
                anchors.insert(attr.identifier.clone());
            }
            Block::Table(table) => {
                anchors.insert(table.attr.identifier.clone());
            }
            Block::Div(attr, inner) => {
                anchors.insert(attr.identifier.clone());
                collect_anchors(inner, anchors);
            }
            _ => {}
        }
    }
    crate::layout::blocks::visit_inlines(blocks, &mut |inlines| {
        for inline in inlines {
            match inline {
                Inline::Span(attr, _) => {
                    anchors.insert(attr.identifier.clone());
                }
                Inline::Cite(citations, _) => {
                    for citation in citations {
                        for text in [&citation.prefix, &citation.suffix] {
                            collect_anchors(&[Block::Plain(text.clone())], anchors);
                        }
                    }
                }
                _ => {}
            }
        }
    });
}

/// Turn links to names into links to anchors, or mark them as spurious.
fn resolve_names(blocks: &mut [Block], anchors: &HashSet<String>) {
    fn resolve(inlines: &mut [Inline], anchors: &HashSet<String>) {
        for inline in inlines {
            if let Inline::Note(blocks) = inline {
                resolve_names(blocks, anchors);
            } else if let Some(inner) = children_mut(inline) {
                resolve(inner, anchors);
            }
            if let Inline::Cite(citations, _) = inline {
                for citation in citations {
                    resolve(&mut citation.prefix, anchors);
                    resolve(&mut citation.suffix, anchors);
                }
            }
            let Inline::Link(attr, label, target) = inline else {
                continue;
            };
            if attr.classes != [NAMED_LINK] {
                continue;
            }
            if anchors.contains(&target.url) {
                attr.classes.clear();
                target.url.insert(0, '#');
            } else {
                *inline = Inline::Span(
                    Attr {
                        key_values: vec![("target".into(), target.url.clone())],
                        ..class_attr(&["spurious-link"])
                    },
                    vec![Inline::Emph(std::mem::take(label))],
                );
            }
        }
    }
    edit_inline_lists(blocks, &mut |inlines| resolve(inlines, anchors));
}
