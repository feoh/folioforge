//! Position-based parser for Pandoc's Markdown dialect family.
//!
//! Pandoc resolves references lazily against the finished document. Here the
//! document is parsed once while collecting definitions; when a look-up missed
//! (or a definition was replaced later), it is parsed again with the complete
//! set. Nested containers are re-parsed from their dedented text.
mod attributes;
mod blocks;
mod inlines;
mod lists;
mod macros;
mod metadata;
mod scan;
mod sequence;
mod tables;
pub(crate) mod tex;

use crate::markdown::{MarkdownError, MarkdownOptions, MarkdownWarning};
use crate::repetition;
use crate::tiki::identifiers::{IdentifierOptions, IdentifierRegistry};
use folio_core::model::{Attr, Block, Inline, MetaValue, Target};
use scan::{Tag, TagKind};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// Upper bound on the source text that note references may replicate.
const MAX_NOTE_EXPANSION: usize = 64 * 1024 * 1024;

/// Upper bound on the source text of citations inside other citations. Each
/// one keeps its text besides its parts, so that a level of nesting repeats
/// everything inside it.
const MAX_NESTED_CITATIONS: usize = 8 * 1024 * 1024;

macro_rules! extensions {
    ($($name:ident),+ $(,)?) => {
        /// Extension switches, resolved once so the hot paths read plain fields.
        #[derive(Clone, Copy)]
        struct Extensions { $($name: bool),+ }
        impl Extensions {
            fn new(options: &MarkdownOptions) -> Self {
                Self { $($name: options.extension_enabled(stringify!($name))),+ }
            }
        }
    };
}

extensions!(
    abbreviations,
    alerts,
    all_symbols_escapable,
    angle_brackets_escapable,
    ascii_identifiers,
    auto_identifiers,
    autolink_bare_uris,
    backtick_code_blocks,
    blank_before_blockquote,
    blank_before_header,
    bracketed_spans,
    citations,
    definition_lists,
    emoji,
    escaped_line_breaks,
    example_lists,
    fancy_lists,
    fenced_code_attributes,
    fenced_code_blocks,
    fenced_divs,
    footnotes,
    four_space_rule,
    gfm_auto_identifiers,
    grid_tables,
    hard_line_breaks,
    header_attributes,
    ignore_line_breaks,
    implicit_figures,
    implicit_header_references,
    inline_code_attributes,
    inline_notes,
    intraword_underscores,
    latex_macros,
    line_blocks,
    link_attributes,
    lists_without_preceding_blankline,
    literate_haskell,
    mark,
    markdown_attribute,
    markdown_in_html_blocks,
    mmd_header_identifiers,
    mmd_link_attributes,
    mmd_title_block,
    multiline_tables,
    native_divs,
    native_spans,
    old_dashes,
    pandoc_title_block,
    pipe_tables,
    raw_attribute,
    raw_html,
    raw_tex,
    short_subsuperscripts,
    shortcut_reference_links,
    simple_tables,
    smart,
    space_in_atx_header,
    spaced_reference_links,
    startnum,
    strikeout,
    subscript,
    superscript,
    table_attributes,
    table_captions,
    task_lists,
    tex_math_dollars,
    tex_math_double_backslash,
    tex_math_single_backslash,
    wikilinks_title_after_pipe,
    wikilinks_title_before_pipe,
    yaml_metadata_block,
);

#[derive(Clone, Debug)]
struct LinkTarget {
    attr: Attr,
    target: Target,
    label: String,
    line: usize,
}

struct Footnote {
    label: String,
    blocks: Vec<Block>,
    source_length: usize,
    line: usize,
    place: String,
}

/// Everything a document defines for use elsewhere in it.
#[derive(Default)]
struct Definitions {
    links: HashMap<String, LinkTarget>,
    footnotes: HashMap<String, Footnote>,
    /// Heading text (as a label) to `#identifier`.
    headings: HashMap<String, String>,
    examples: HashMap<String, i64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum QuoteContext {
    None,
    Single,
    Double,
}

/// The state to return to when a construct does not close.
#[derive(Clone, Copy)]
struct Checkpoint {
    pos: usize,
    last_word: usize,
    note_number: i64,
    macros: usize,
    warnings: usize,
}

/// Nesting from which failed constructs are remembered between readings.
/// Shallower texts are cheap to read twice.
const REREAD_DEPTH: usize = 3;

/// Constructs known not to close, with their start.
type FailedConstructs = HashSet<(Construct, usize)>;

/// Where a text comes from, for the places that warnings name.
#[derive(Clone, Copy, Debug)]
enum Origin {
    /// Lines and columns count from 0. Pandoc adds its own empty lines at the end
    /// of a text, so the last line is not that of `text`.
    Input {
        line: usize,
        column: usize,
        last_line: usize,
    },
    /// Pandoc counts from the start of the text too.
    Unknown,
}

/// The commands in an Org or Textile document. It remembers what a search
/// for the end of an environment found, so that many of them take linear time.
pub(crate) struct InlineCommands(tex::EnvironmentSearches);

impl InlineCommands {
    pub(crate) fn new(text: &str) -> Self {
        Self(tex::EnvironmentSearches::new(text))
    }

    /// The length of the command or definition at `from` in the same text. It can
    /// end in white space.
    pub(crate) fn length(&self, text: &str, from: usize) -> Option<usize> {
        let rest = &text[from..];
        // Some definitions end without a brace in Markdown, but not in Org.
        let is_expanded = rest.starts_with("\\edef") || rest.starts_with("\\xdef");
        let is_braced = |length: &usize| !is_expanded || rest[..*length].ends_with('}');
        // The name of an environment is on the same line there.
        let is_on_line = |_: &usize| {
            tex::command(rest).is_none_or(|(name, length)| {
                let next = tex::skip_spaces(rest, length);
                !name.ends_with("environment") || !rest[next..].starts_with(['\n', '%'])
            })
        };
        macros::inline_definition_length(rest)
            .filter(is_braced)
            .filter(is_on_line)
            .or_else(|| tex::org_inline_command(rest, self.searches_from(from)))
    }

    /// The same in a paragraph of Textile.
    pub(crate) fn textile_length(&self, text: &str, from: usize) -> Option<usize> {
        let rest = &text[from..];
        macros::inline_definition_length(rest)
            .or_else(|| tex::textile_inline_command(rest, self.searches_from(from)))
    }

    /// The length of the TeX block at `from` in Textile. Some take all of the text.
    pub(crate) fn textile_block_length(&self, text: &str, from: usize) -> Option<usize> {
        let rest = &text[from..];
        if tex::ends_input(rest) {
            return Some(rest.len());
        }
        let length = tex::block_within(rest, Some(self.searches_from(from)))?;
        Some(if tex::starts_document(rest) {
            rest.len()
        } else {
            length
        })
    }

    fn searches_from(&self, from: usize) -> tex::SearchesFrom<'_> {
        tex::SearchesFrom {
            searches: &self.0,
            from,
        }
    }
}

/// One text being parsed, with look-ups memoized for that text only.
struct Source {
    text: Rc<str>,
    origin: Origin,
    /// A place and its column, which the next one can count from.
    column: Cell<(usize, usize)>,
    pos: usize,
    /// Position right after the last word, for intraword checks.
    last_word: usize,
    /// The brackets in paragraphs, and those in headings, where no pair holds a
    /// line feed.
    brackets: [Brackets; 2],
    failed: FailedConstructs,
    /// The last `'` that can close a quotation and the last `)`.
    last_quote: OnceCell<Option<usize>>,
    last_parenthesis: OnceCell<Option<usize>>,
    /// The last end tag of each element, by its name.
    last_end_tags: RefCell<HashMap<String, Option<usize>>>,
    /// Where elements start and end, if they were looked at.
    element_ends: RefCell<HashMap<usize, Option<usize>>>,
    /// For the length of a fence, the end of the text already searched.
    unclosed_code: HashMap<(char, usize), usize>,
    /// The last place of each mark that ends a comment or declaration.
    last_marks: RefCell<HashMap<&'static str, Option<usize>>>,
    /// For each mark that ends math, where the last search for it began and
    /// where that found it.
    next_marks: RefCell<HashMap<&'static str, (usize, Option<usize>)>>,
    /// Where TeX environments begin, and how each of them ends.
    environments: OnceCell<HashMap<usize, tex::EnvironmentEnd>>,
    environment_searches: OnceCell<tex::EnvironmentSearches>,
    /// The last brace that no other closes.
    open_brace: OnceCell<Option<usize>>,
    /// Where the last search for the end of a paragraph began, and that end.
    paragraph_end: Cell<Option<(usize, usize)>>,
    /// Where the lines end.
    line_ends: OnceCell<Vec<usize>>,
    /// The text up to the next space, as last looked at.
    unbroken: Cell<Option<Unbroken>>,
    /// Start and end of the last run of backticks.
    backticks: Cell<(usize, usize)>,
    /// The backticks of the paragraph that was last searched for them.
    code_marks: RefCell<Option<CodeMarks>>,
    /// The dollar signs of the paragraph that was last searched for them.
    dollar_marks: RefCell<Option<DollarMarks>>,
}

/// Text without a space, which can consist of any number of words.
#[derive(Clone, Copy)]
struct Unbroken {
    start: usize,
    end: usize,
    last_at_sign: Option<usize>,
    last_colon: Option<usize>,
    last_angle: Option<usize>,
}

/// The brackets that were looked at. A search starts only at a bracket in the
/// text of a paragraph: the source of a code block can look like a TeX command
/// that runs on after it.
#[derive(Default)]
struct Brackets {
    /// The matching `]` of each `[`, if it has one.
    pairs: HashMap<usize, Option<usize>>,
    searched_to: usize,
    /// How many searches began before that place.
    repeated: usize,
}

/// A command in the address of a link can hide the brackets after it from the
/// search, though they are text. Looking again for each of them would take
/// quadratic time.
const MAX_REPEATED_SEARCHES: usize = 256;

/// The backticks in a paragraph. Going through the paragraph for each code
/// span that opens would take quadratic time.
struct CodeMarks {
    from: usize,
    limit: usize,
    in_list_item: bool,
    /// Where runs of backticks start, by their length.
    runs: HashMap<usize, Vec<usize>>,
    /// Line ends that no code span crosses.
    breaks: Vec<usize>,
}

/// The dollar signs in a paragraph, each with those that can close math that
/// starts there. Going through the paragraph for each of them would take
/// quadratic time.
struct DollarMarks {
    from: usize,
    limit: usize,
    dollars: Vec<(usize, Closing)>,
    /// The line ends of comments.
    comment_ends: Vec<usize>,
}

/// The first `$` and the first `$$` after a place that are outside braces
/// opened after it.
#[derive(Clone, Copy, Default)]
struct Closing {
    single: Option<usize>,
    double: Option<usize>,
}

impl DollarMarks {
    fn new(text: &str, from: usize, limit: usize) -> Self {
        let bytes = &text.as_bytes()[..limit];
        let mut marks = Vec::new();
        let mut comment_ends = Vec::new();
        let mut at = from;
        while at < limit {
            match bytes[at] {
                b'%' => {
                    let length = bytes[at..].iter().position(|byte| *byte == b'\n');
                    // A comment without an end is none.
                    if let Some(length) = length {
                        at += length;
                        comment_ends.push(at);
                    }
                }
                b'\\' => {
                    // Only some dialects escape a dollar sign, so it may open math.
                    if bytes.get(at + 1) == Some(&b'$') {
                        marks.push((at + 1, b'\\'));
                    }
                    at += 1;
                }
                mark @ (b'$' | b'{' | b'}') => marks.push((at, mark)),
                _ => {}
            }
            at += 1;
        }
        let mut dollars = Vec::new();
        // From the end back: what follows here, last, and what follows outside
        // each pair of braces around it.
        let mut following = vec![Closing::default()];
        for (at, mark) in marks.into_iter().rev() {
            let mut here = following.pop().unwrap_or_default();
            match mark {
                b'}' => following.extend([here, here]),
                // Math does not end after a brace that stays open.
                b'{' if following.is_empty() => following.push(Closing::default()),
                b'{' => {}
                _ => {
                    dollars.push((at, here));
                    if mark == b'$' {
                        here.single = Some(at);
                        if bytes.get(at + 1) == Some(&b'$') {
                            here.double = Some(at);
                        }
                    }
                    following.push(here);
                }
            }
        }
        dollars.reverse();
        Self {
            from,
            limit,
            dollars,
            comment_ends,
        }
    }

    /// Whether the line before `at` ends in a comment.
    fn follows_comment(&self, at: usize) -> bool {
        at.checked_sub(1)
            .is_some_and(|end| self.comment_ends.binary_search(&end).is_ok())
    }

    fn closing(&self, at: usize) -> Option<Closing> {
        let index = self
            .dollars
            .binary_search_by_key(&at, |(place, _)| *place)
            .ok()?;
        Some(self.dollars[index].1)
    }
}

impl Source {
    fn new(text: Rc<str>, origin: Origin) -> Self {
        Self {
            text,
            origin,
            column: Cell::new((0, 0)),
            pos: 0,
            last_word: usize::MAX,
            brackets: Default::default(),
            failed: HashSet::new(),
            last_quote: OnceCell::new(),
            last_parenthesis: OnceCell::new(),
            last_end_tags: RefCell::default(),
            element_ends: RefCell::default(),
            unclosed_code: HashMap::new(),
            last_marks: RefCell::default(),
            next_marks: RefCell::default(),
            environments: OnceCell::new(),
            environment_searches: OnceCell::new(),
            open_brace: OnceCell::new(),
            paragraph_end: Cell::new(None),
            line_ends: OnceCell::new(),
            unbroken: Cell::new(None),
            backticks: Cell::new((0, 0)),
            code_marks: RefCell::default(),
            dollar_marks: RefCell::default(),
        }
    }

    /// Number of characters before `at` in its line.
    fn column(&self, at: usize) -> usize {
        let line = self.lines_before(at);
        let start = line
            .checked_sub(1)
            .map_or(0, |line| self.line_ends()[line] + 1);
        let (from, column) = Some(self.column.get())
            .filter(|(from, _)| (start..=at).contains(from))
            .unwrap_or((start, 0));
        let column = column + self.text[from..at].chars().count();
        self.column.set((at, column));
        column
    }

    /// The origin of the text from `at` on, up to the last of `lines` more lines.
    fn origin_from(&self, at: usize, lines: usize) -> Origin {
        match self.origin {
            Origin::Input { line, column, .. } => {
                let before = self.lines_before(at);
                let line = line + before;
                let is_first = before == 0;
                Origin::Input {
                    line,
                    column: self.column(at) + if is_first { column } else { 0 },
                    last_line: line + lines,
                }
            }
            Origin::Unknown => Origin::Unknown,
        }
    }

    /// Number of lines that end before `at`.
    fn lines_before(&self, at: usize) -> usize {
        self.line_ends().partition_point(|end| *end < at)
    }

    /// The end of the line that `at` is in. Block parsers ask for it at every
    /// element of a line.
    fn line_end(&self, at: usize) -> usize {
        self.line_ends()
            .get(self.lines_before(at))
            .copied()
            .unwrap_or(self.text.len())
    }

    fn line_ends(&self) -> &[usize] {
        self.line_ends
            .get_or_init(|| self.text.match_indices('\n').map(|(at, _)| at).collect())
    }

    /// Where the next empty line begins, or the end of the text.
    fn paragraph_end(&self, at: usize) -> usize {
        if let Some((from, end)) = self.paragraph_end.get()
            && (from..=end).contains(&at)
        {
            return end;
        }
        let end = self.text[at..]
            .find("\n\n")
            .map_or(self.text.len(), |length| at + length);
        self.paragraph_end.set(Some((at, end)));
        end
    }

    /// The end of the text from `at` to the next space, and the marks in it.
    fn unbroken(&self, at: usize) -> Unbroken {
        let known = self
            .unbroken
            .get()
            .filter(|known| (known.start..known.end).contains(&at));
        let found = known.unwrap_or_else(|| {
            let rest = &self.text[at..];
            let text = &rest[..rest.find(scan::is_space).unwrap_or(rest.len())];
            Unbroken {
                start: at,
                end: at + text.len(),
                last_at_sign: text.rfind('@').map(|sign| at + sign),
                last_colon: text.rfind(':').map(|colon| at + colon),
                last_angle: text.rfind('>').map(|angle| at + angle),
            }
        });
        self.unbroken.set(Some(found));
        let follows = |place: &usize| *place >= at;
        Unbroken {
            start: at,
            end: found.end,
            last_at_sign: found.last_at_sign.filter(follows),
            last_colon: found.last_colon.filter(follows),
            last_angle: found.last_angle.filter(follows),
        }
    }

    /// Number of backticks at `at`.
    fn backticks(&self, at: usize) -> usize {
        let (start, end) = self.backticks.get();
        if (start..end).contains(&at) {
            return end - at;
        }
        let run = scan::run(&self.text[at..], '`');
        self.backticks.set((at, at + run));
        run
    }

    /// Whether `mark` comes after `at`.
    fn has_mark_after(&self, mark: &'static str, at: usize) -> bool {
        let mut marks = self.last_marks.borrow_mut();
        let last = marks.entry(mark).or_insert_with(|| self.text.rfind(mark));
        last.is_some_and(|last| last >= at)
    }

    /// The first place of `mark` from `at` on.
    fn next_mark(&self, mark: &'static str, at: usize) -> Option<usize> {
        let mut marks = self.next_marks.borrow_mut();
        if let Some((from, found)) = marks.get(mark)
            && *from <= at
            && found.is_none_or(|found| at <= found)
        {
            return *found;
        }
        let found = self.text[at..].find(mark).map(|length| at + length);
        marks.insert(mark, (at, found));
        found
    }

    fn searches_from(&self, from: usize) -> tex::SearchesFrom<'_> {
        let searches = self
            .environment_searches
            .get_or_init(|| tex::EnvironmentSearches::new(&self.text));
        tex::SearchesFrom { searches, from }
    }

    /// How the TeX environment that begins at `at` ends.
    fn environment_end(&self, at: usize) -> Option<tex::EnvironmentEnd> {
        if !self.text[at..].starts_with("\\begin{") {
            return None;
        }
        self.environments
            .get_or_init(|| tex::environments(&self.text))
            .get(&at)
            .copied()
    }

    /// The end of the consecutive raw TeX blocks at `at`.
    fn tex_blocks(&self, at: usize) -> Option<usize> {
        let block = |at: usize| match self.environment_end(at) {
            Some(_) if tex::begins_document(&self.text[at..]) => {
                self.has_document_body(at).then_some(self.text.len())
            }
            Some(tex::EnvironmentEnd::Missing) => None,
            Some(tex::EnvironmentEnd::First(end)) => {
                (!tex::is_math_environment(&self.text[at..])).then_some(end)
            }
            _ => tex::markdown_block(&self.text[at..], self.searches_from(at))
                .map(|length| at + length),
        };
        let block = |at: usize| {
            if tex::ends_input(&self.text[at..]) {
                return Some(self.text.len());
            }
            let end = block(at)?;
            if tex::starts_document(&self.text[at..]) {
                return self.document_end(end);
            }
            Some(end)
        };
        let mut end = block(at)?;
        while let Some(next) = block(tex::after_block(&self.text, end)) {
            end = next;
        }
        Some(end)
    }

    /// The end of the TeX document whose class ends at `start`: all of the text, or
    /// up to a body that has no end. A brace that stays open leaves the class
    /// unread.
    fn document_end(&self, start: usize) -> Option<usize> {
        let last = self
            .open_brace
            .get_or_init(|| tex::last_open_brace(&self.text));
        if last.is_some_and(|last| last >= start) {
            return None;
        }
        let mut depth = 0usize;
        let mut at = start;
        while let Some(mark) = self.next_tex_mark(at) {
            let rest = &self.text[mark..];
            match rest.as_bytes()[0] {
                b'{' => depth += 1,
                b'}' => depth = depth.saturating_sub(1),
                _ if depth == 0 && tex::begins_document(rest) => {
                    return Some(if self.has_document_body(mark) {
                        self.text.len()
                    } else {
                        mark
                    });
                }
                _ => {}
            }
            at = tex::after_mark(&self.text, mark);
        }
        Some(self.text.len())
    }

    /// Whether the `\begin{document}` at `start` has an end. Nothing can stay open
    /// before that, and no other document can begin.
    fn has_document_body(&self, start: usize) -> bool {
        if !self.has_mark_after("\\end{document}", start) {
            return false;
        }
        let mut depth = 0usize;
        let mut at = tex::after_mark(&self.text, start);
        while let Some(mark) = self.next_tex_mark(at) {
            let rest = &self.text[mark..];
            match rest.as_bytes()[0] {
                b'{' => depth += 1,
                b'}' if depth == 0 => return false,
                b'}' => depth -= 1,
                _ if rest.starts_with("\\end{document}") => return depth == 0,
                _ if tex::begins_document(rest)
                    || self.environment_end(mark) == Some(tex::EnvironmentEnd::Missing) =>
                {
                    return false;
                }
                _ => {}
            }
            at = tex::after_mark(&self.text, mark);
        }
        false
    }

    /// The next brace or backslash from `at` on that is not in a comment.
    fn next_tex_mark(&self, mut at: usize) -> Option<usize> {
        loop {
            at += self.text[at..].find(['\\', '%', '{', '}'])?;
            if !self.text[at..].starts_with('%') {
                return Some(at);
            }
            at += self.text[at..].find('\n')?;
        }
    }

    /// The HTML tag, comment or declaration at `at`.
    fn html_tag(&self, at: usize) -> Option<Tag> {
        let text = &self.text[at..];
        for (start, end) in [("<!--", "-->"), ("<?", ">"), ("<![CDATA[", "]]>")] {
            if text.starts_with(start) && !self.has_mark_after(end, at) {
                return None;
            }
        }
        scan::html_tag(text)
    }

    /// The end of the element that `open` starts at `at`.
    fn element_end(&self, at: usize, open: &Tag) -> Option<usize> {
        if open.kind != TagKind::Open || open.self_closing {
            return None;
        }
        if matches!(open.name.as_str(), "script" | "style" | "textarea") {
            return scan::verbatim_element(&self.text[at..], open).map(|length| at + length);
        }
        let mut ends = self.element_ends.borrow_mut();
        if let Some(end) = ends.get(&at) {
            return *end;
        }
        ends.extend(scan::element_ends(&self.text, at, open));
        ends.get(&at).copied().flatten()
    }

    /// Whether a `'` that can close a quotation comes after `at`.
    fn closes_quotation(&self, at: usize) -> bool {
        let last = self.last_quote.get_or_init(|| {
            self.text.rmatch_indices('\'').map(|(at, _)| at).find(|at| {
                let next = self.text[at + 1..].chars().next();
                !next.is_some_and(crate::tiki::identifiers::is_alpha_num)
            })
        });
        last.is_some_and(|last| last >= at)
    }

    fn closes_parenthesis(&self, at: usize) -> bool {
        let last = self.last_parenthesis.get_or_init(|| self.text.rfind(')'));
        last.is_some_and(|last| last >= at)
    }

    /// Whether an end tag of the element comes after `at`.
    fn closes_element(&self, name: &str, at: usize) -> bool {
        let mut tags = self.last_end_tags.borrow_mut();
        let last = tags.entry(name.to_owned()).or_insert_with(|| {
            self.text.rmatch_indices("</").map(|(at, _)| at).find(|at| {
                self.text.as_bytes()[at + 2..]
                    .get(..name.len())
                    .is_some_and(|found| found.eq_ignore_ascii_case(name.as_bytes()))
            })
        });
        last.is_some_and(|last| last >= at)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Construct {
    Mark,
    SingleQuote,
    Span,
    Strikeout,
    Subscript,
    Superscript,
}

struct Parser<'o> {
    source: Source,
    options: &'o MarkdownOptions,
    ext: Extensions,
    known: Option<Definitions>,
    defined: Definitions,
    /// A look-up failed or a definition was replaced; parse again.
    incomplete: bool,
    metadata: BTreeMap<String, MetaValue>,
    warnings: Vec<MarkdownWarning>,
    /// Those that Pandoc gives at the end.
    late_warnings: Vec<MarkdownWarning>,
    /// Labels of the notes that the text refers to.
    used_notes: HashSet<String>,
    error: Option<MarkdownError>,
    identifiers: IdentifierRegistry,
    next_example: i64,
    note_number: i64,
    depth: usize,
    /// Nested text (list item, quote, note) has no direct source position.
    nested: usize,
    in_list_item: bool,
    in_note: bool,
    /// A line feed ends the text here.
    in_heading: bool,
    /// Treat every reference as undefined, as automatic identifiers do.
    unresolved: bool,
    /// Number of citations around the current text.
    citation_depth: usize,
    /// Length of the text of all nested citations so far.
    nested_citations: usize,
    /// Citations here belong to the enclosing inline note.
    in_inline_note: bool,
    links_allowed: bool,
    quote: QuoteContext,
    html_block: Option<String>,
    markdown_attribute: bool,
    div_level: usize,
    macros: macros::Macros,
    /// Failed constructs of deeply nested texts, which an enclosing construct
    /// that does not close makes the parser read again.
    nested_failures: HashMap<(Rc<str>, bool), FailedConstructs>,
}

/// Result of parsing a complete document.
pub(crate) struct Parsed {
    pub metadata: BTreeMap<String, MetaValue>,
    pub blocks: Vec<Block>,
    pub warnings: Vec<MarkdownWarning>,
    pub links: Vec<(String, String, Target, usize)>,
    pub footnotes: Vec<(String, String, Vec<Block>, usize)>,
}

pub(crate) fn parse(source: &str, options: &MarkdownOptions) -> Result<Parsed, MarkdownError> {
    let mut text = String::with_capacity(source.len() + 2);
    text.push_str(source);
    text.push_str("\n\n");
    let text: Rc<str> = text.into();
    let mut parser = Parser::new(Rc::clone(&text), options, None);
    let mut blocks = parser.document();
    if parser.incomplete && parser.error.is_none() {
        // A document can fill most of the memory there is, so not two of them.
        drop(blocks);
        let known = std::mem::take(&mut parser.defined);
        parser = Parser::new(text, options, Some(known));
        blocks = parser.document();
    }
    if let Some(error) = parser.error {
        return Err(error);
    }
    parser.warn_about_unused_notes();
    let mut expander = NoteExpander {
        notes: &parser.defined.footnotes,
        budget: MAX_NOTE_EXPANSION,
    };
    expander.blocks(&mut blocks)?;
    for value in parser.metadata.values_mut() {
        expander.metadata(value)?;
    }
    Ok(Parsed {
        metadata: parser.metadata,
        blocks,
        warnings: parser.warnings,
        links: parser
            .defined
            .links
            .into_iter()
            .map(|(key, link)| (key, link.label, link.target, link.line))
            .collect(),
        footnotes: parser
            .defined
            .footnotes
            .into_iter()
            .map(|(key, note)| (key, note.label, note.blocks, note.line))
            .collect(),
    })
}

/// The value of a YAML file as metadata, whose strings are Markdown.
pub(crate) fn metadata_file(
    source: &str,
    options: &MarkdownOptions,
) -> Result<MetaValue, MarkdownError> {
    let value = super::yaml::file(source).map_err(|message| MarkdownError { line: 0, message })?;
    let mut parser = Parser::new("".into(), options, None);
    let mut metadata = parser.metadata_value(value.clone());
    if parser.incomplete && parser.error.is_none() {
        let known = std::mem::take(&mut parser.defined);
        parser = Parser::new("".into(), options, Some(known));
        metadata = parser.metadata_value(value);
    }
    if let Some(error) = parser.error {
        return Err(error);
    }
    NoteExpander {
        notes: &parser.defined.footnotes,
        budget: MAX_NOTE_EXPANSION,
    }
    .metadata(&mut metadata)?;
    Ok(metadata)
}

impl<'o> Parser<'o> {
    fn new(text: Rc<str>, options: &'o MarkdownOptions, known: Option<Definitions>) -> Self {
        Self {
            source: Source::new(Rc::clone(&text), document_origin(&text, &options.inputs)),
            options,
            ext: Extensions::new(options),
            known,
            defined: Definitions::default(),
            incomplete: false,
            metadata: BTreeMap::new(),
            warnings: Vec::new(),
            late_warnings: Vec::new(),
            used_notes: HashSet::new(),
            error: None,
            identifiers: IdentifierRegistry::default(),
            next_example: 1,
            note_number: 0,
            depth: 0,
            nested: 0,
            nested_failures: HashMap::new(),
            in_list_item: false,
            in_note: false,
            in_heading: false,
            unresolved: false,
            citation_depth: 0,
            nested_citations: 0,
            in_inline_note: false,
            links_allowed: true,
            quote: QuoteContext::None,
            html_block: None,
            markdown_attribute: false,
            div_level: 0,
            macros: macros::Macros::default(),
        }
    }

    fn document(&mut self) -> Vec<Block> {
        self.title_block();
        self.blocks()
    }

    fn text(&self) -> Rc<str> {
        Rc::clone(&self.source.text)
    }

    fn rest(&self) -> &str {
        &self.source.text[self.source.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn at_end(&self) -> bool {
        self.source.pos >= self.source.text.len()
    }

    /// End of the line containing `at` (the position of its line feed).
    fn line_end(&self, at: usize) -> usize {
        self.source.line_end(at)
    }

    /// Whether a line feed ends the line at `at`. The last line of a metadata
    /// value has none, and a block that needs one does not start there.
    fn is_ended(&self, at: usize) -> bool {
        self.line_end(at) < self.source.text.len()
    }

    fn next_line(&self, at: usize) -> usize {
        (self.line_end(at) + 1).min(self.source.text.len())
    }

    /// Whether only blanks separate `at` from its line feed.
    fn blank_at(&self, at: usize) -> bool {
        self.source.text[at..]
            .trim_start_matches([' ', '\t', '\r'])
            .starts_with('\n')
    }

    /// First position after any blank lines starting at `at`.
    fn skip_blank_lines(&self, mut at: usize) -> usize {
        while self.blank_at(at) {
            at = self.next_line(at);
        }
        at
    }

    /// Skip blanks and at most one line feed.
    fn skip_spaces_newline(&self, at: usize) -> usize {
        let text = &self.source.text;
        let at = at + scan::spaces(&text[at..]);
        if text[at..].starts_with('\n') {
            at + 1 + scan::spaces(&text[at + 1..])
        } else {
            at
        }
    }

    /// The line of the document that `at` is in, from 1.
    fn line_number(&self, at: usize) -> usize {
        let line = match self.source.origin {
            Origin::Input { line, .. } => line,
            Origin::Unknown => 0,
        };
        line + self.source.lines_before(at) + 1
    }

    /// How a warning names the place `at`.
    fn place(&self, at: usize) -> String {
        let lines = self.source.lines_before(at);
        let column = self.source.column(at);
        let Origin::Input {
            line,
            column: first,
            last_line,
        } = self.source.origin
        else {
            return format!("_chunk line {} column {}", lines + 1, column + 1);
        };
        let column = column + 1 + if lines == 0 { first } else { 0 };
        let line = if at == self.source.text.len() {
            last_line
        } else {
            (line + lines).min(last_line)
        };
        let inputs = &self.options.inputs;
        let input = inputs.partition_point(|(start, _)| *start <= line);
        match input.checked_sub(1).map(|input| &inputs[input]) {
            Some((start, name)) if !name.is_empty() => {
                format!("{name} line {} column {column}", line - start + 1)
            }
            Some((start, _)) => format!("line {} column {column}", line - start + 1),
            None => format!("line {} column {column}", line + 1),
        }
    }

    fn warn(&mut self, at: usize, message: String) {
        let line = self.line_number(at);
        self.warnings.push(MarkdownWarning { line, message });
    }

    fn warn_late(&mut self, at: usize, message: String) {
        let line = self.line_number(at);
        self.late_warnings.push(MarkdownWarning { line, message });
    }

    fn warn_about_unused_notes(&mut self) {
        let mut unused = self
            .defined
            .footnotes
            .iter()
            .filter(|(label, _)| !self.used_notes.contains(*label))
            .collect::<Vec<_>>();
        unused.sort_by_key(|(label, _)| *label);
        self.warnings
            .extend(unused.into_iter().map(|(label, note)| MarkdownWarning {
                line: note.line,
                message: format!(
                    "Note with key '{label}' defined at {} but not used.",
                    note.place
                ),
            }));
        self.warnings.append(&mut self.late_warnings);
    }

    /// Record what the raw TeX at `at` defines, and expand its macros.
    fn expand_code(&mut self, raw: &str, at: usize) -> String {
        let expanded = macros::expand_code(raw, &mut self.macros);
        for definition in expanded.ignored {
            let at = at + definition.offset;
            let place = if definition.is_placed {
                self.place(at)
            } else {
                "chunk line 1 column 1".to_owned()
            };
            let name = definition.name;
            self.warn(
                at,
                format!("Macro '{name}' already defined, ignoring at {place}"),
            );
        }
        self.warn_about_toggles(expanded.toggles, at);
        expanded.text
    }

    /// The raw TeX at `at` if macros stay as they are.
    fn unexpanded_code(&mut self, raw: &str, at: usize) -> String {
        if raw.contains("\\iftoggle") {
            let expanded = macros::expand_code(raw, &mut macros::Macros::default());
            self.warn_about_toggles(expanded.toggles, at);
        }
        raw.to_owned()
    }

    fn warn_about_toggles(&mut self, toggles: Vec<macros::UndefinedToggle>, at: usize) {
        for toggle in toggles {
            let at = at + toggle.offset;
            let place = self.place(at);
            self.warn(at, format!("Undefined toggle '{}' at {place}", toggle.name));
        }
    }

    fn fail(&mut self, at: usize, message: String) {
        if self.error.is_none() {
            let line = if self.nested == 0 {
                self.line_number(at)
            } else {
                0
            };
            self.error = Some(MarkdownError { line, message });
        }
        self.source.pos = self.source.text.len();
    }

    /// Run `body` one nesting level deeper, or record the limit error.
    fn deeper<T: Default>(&mut self, body: impl FnOnce(&mut Self) -> T) -> T {
        if self.error.is_some() {
            self.source.pos = self.source.text.len();
            return T::default();
        }
        if self.depth >= self.options.max_depth {
            let limit = self.options.max_depth;
            self.fail(
                self.source.pos,
                format!("block nesting limit {limit} exceeded"),
            );
            return T::default();
        }
        self.depth += 1;
        let result = body(self);
        self.depth -= 1;
        result
    }

    /// Parse separate text with `body`, then continue in the current text.
    fn nested<T: Default>(
        &mut self,
        text: String,
        origin: Origin,
        body: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.deeper(|parser| {
            let text: Rc<str> = text.into();
            let key = (Rc::clone(&text), parser.links_allowed);
            let mut source = Source::new(text, origin);
            if let Some(failed) = parser.nested_failures.get(&key) {
                source.failed.clone_from(failed);
            }
            let outer = std::mem::replace(&mut parser.source, source);
            parser.nested += 1;
            let result = body(parser);
            parser.nested -= 1;
            let inner = std::mem::replace(&mut parser.source, outer);
            if parser.nested >= REREAD_DEPTH && !inner.failed.is_empty() {
                parser.nested_failures.insert(key, inner.failed);
            }
            if parser.error.is_some() {
                parser.source.pos = parser.source.text.len();
            }
            result
        })
    }

    fn nested_blocks(&mut self, mut text: String, origin: Origin) -> Vec<Block> {
        text.push_str("\n\n");
        self.nested(text, origin, |parser| parser.blocks())
    }

    fn nested_inlines(&mut self, text: String) -> Vec<Inline> {
        self.nested(text, Origin::Unknown, |parser| parser.all_inlines())
    }

    /// Parse a part of the current text.
    fn part_inlines(&mut self, start: usize, end: usize) -> Vec<Inline> {
        let text = self.source.text[start..end].to_owned();
        let lines = self.source.lines_before(end) - self.source.lines_before(start);
        let origin = self.source.origin_from(start, lines);
        self.nested(text, origin, |parser| parser.all_inlines())
    }

    fn definitions(&self) -> &Definitions {
        self.known.as_ref().unwrap_or(&self.defined)
    }

    fn find_link(&mut self, label: &str) -> Option<(Attr, Target)> {
        if self.unresolved {
            return None;
        }
        let key = scan::normalize_label(label);
        if let Some(link) = self.definitions().links.get(&key) {
            return Some((
                repetition::copy(&link.attr)?,
                repetition::copy(&link.target)?,
            ));
        }
        if self.ext.implicit_header_references
            && let Some(url) = self.definitions().headings.get(&key)
        {
            let target = Target {
                url: repetition::copy(url)?,
                title: String::new(),
            };
            // An explicit definition further on would take precedence.
            self.incomplete = true;
            return Some((Attr::empty(), target));
        }
        self.incomplete = true;
        None
    }

    /// A link target as seen from outside the directory of the source.
    fn rebased(&self, mut url: String) -> String {
        if let Some(directory) = &self.options.link_base {
            let scheme = url.find(':').is_some_and(|end| {
                url[..end]
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
            });
            if !scheme {
                crate::common::rebase_target(directory, &mut url);
            }
        }
        url
    }

    fn has_footnote(&mut self, label: &str) -> bool {
        let found = self.definitions().footnotes.contains_key(label);
        if self.links_allowed {
            self.used_notes.insert(label.to_owned());
        }
        self.incomplete |= !found;
        found
    }

    fn register_heading(&mut self, attr: &mut Attr, inlines: &[Inline], raw: &str) {
        if attr.identifier.is_empty() {
            let without_references = raw.contains(['[', '@']).then(|| {
                let number = self.note_number;
                self.unresolved = true;
                let macros = self.macros.checkpoint();
                let warnings = self.warnings.len();
                // A space before closing marks is not part of the heading.
                let inlines = self.nested_inlines(raw.trim_end().to_owned());
                self.unresolved = false;
                self.note_number = number;
                self.macros.restore(macros);
                self.warnings.truncate(warnings);
                inlines
            });
            let inlines = without_references.as_deref().unwrap_or(inlines);
            attr.identifier = self.identifiers.register(
                IdentifierOptions {
                    auto: self.ext.auto_identifiers,
                    gfm: self.ext.gfm_auto_identifiers,
                    ascii: self.ext.ascii_identifiers,
                },
                inlines,
            );
        } else {
            if !self.identifiers.reserve(&attr.identifier) {
                let at = self.skip_blank_lines(self.source.pos);
                let place = self.place(at);
                let message = format!("Duplicate identifier '{}' at {place}", attr.identifier);
                self.warn_late(at, message);
            }
        }
        if self.ext.implicit_header_references {
            self.defined
                .headings
                .entry(scan::normalize_label(raw))
                .or_insert_with(|| format!("#{}", attr.identifier));
        }
    }
}

/// Pandoc completes the last input to two line ends and adds one more.
fn document_origin(text: &str, inputs: &[(usize, String)]) -> Origin {
    let lines = text.bytes().filter(|byte| *byte == b'\n').count();
    let first = inputs.last().map_or(0, |(line, _)| *line);
    let line_ends = text.len() - text.trim_end_matches('\n').len();
    // The caller of the parser added two.
    let own = line_ends
        .saturating_sub(2)
        .min(lines.saturating_sub(2 + first));
    Origin::Input {
        line: 0,
        column: 0,
        last_line: lines.saturating_sub(2) - own + own.max(2) + 1,
    }
}

/// Not expressible in source: raw formats never contain control characters.
const NOTE_MARKER: &str = "\u{0}footnote";

/// Replaces note placeholders with the referenced blocks. Notes never contain
/// placeholders themselves, so expansion is a single level deep.
struct NoteExpander<'a> {
    notes: &'a HashMap<String, Footnote>,
    budget: usize,
}

impl NoteExpander<'_> {
    fn metadata(&mut self, value: &mut MetaValue) -> Result<(), MarkdownError> {
        match value {
            MetaValue::Map(values) => values.values_mut().try_for_each(|v| self.metadata(v)),
            MetaValue::List(values) => values.iter_mut().try_for_each(|v| self.metadata(v)),
            MetaValue::Inlines(inlines) => self.inlines(inlines),
            MetaValue::Blocks(blocks) => self.blocks(blocks),
            MetaValue::Bool(_) | MetaValue::String(_) => Ok(()),
        }
    }

    fn blocks(&mut self, blocks: &mut [Block]) -> Result<(), MarkdownError> {
        for block in blocks {
            match block {
                Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                    self.inlines(inlines)?;
                }
                Block::LineBlock(lines) => lines.iter_mut().try_for_each(|l| self.inlines(l))?,
                Block::BlockQuote(inner) | Block::Div(_, inner) => self.blocks(inner)?,
                Block::OrderedList(_, items) | Block::BulletList(items) => {
                    items.iter_mut().try_for_each(|item| self.blocks(item))?;
                }
                Block::DefinitionList(items) => {
                    for (term, definitions) in items {
                        self.inlines(term)?;
                        definitions.iter_mut().try_for_each(|d| self.blocks(d))?;
                    }
                }
                Block::Table(table) => {
                    self.blocks(&mut table.caption.long)?;
                    let bodies = table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    });
                    for row in table
                        .head
                        .rows
                        .iter_mut()
                        .chain(bodies)
                        .chain(table.foot.rows.iter_mut())
                    {
                        for cell in &mut row.cells {
                            self.blocks(&mut cell.blocks)?;
                        }
                    }
                }
                Block::Figure(_, caption, content) => {
                    self.blocks(&mut caption.long)?;
                    self.blocks(content)?;
                }
                Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
            }
        }
        Ok(())
    }

    fn inlines(&mut self, inlines: &mut [Inline]) -> Result<(), MarkdownError> {
        for inline in inlines {
            match inline {
                Inline::Note(blocks) => {
                    if let [Block::RawBlock(format, label)] = blocks.as_slice()
                        && format == NOTE_MARKER
                    {
                        let (number, label) = label.split_once(' ').unwrap_or_default();
                        let number = number.parse().unwrap_or_default();
                        let note = self.notes.get(label);
                        let length = note.map_or(0, |note| note.source_length);
                        self.budget =
                            self.budget
                                .checked_sub(length)
                                .ok_or_else(|| MarkdownError {
                                    line: 0,
                                    message: "footnote references expand beyond the 64 MiB limit"
                                        .into(),
                                })?;
                        *blocks = note
                            .and_then(|note| repetition::copy(&note.blocks))
                            .unwrap_or_default();
                        renumber_note(blocks, number);
                    } else {
                        self.blocks(blocks)?;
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
                | Inline::Span(_, children) => self.inlines(children)?,
                Inline::Cite(citations, children) => {
                    for citation in citations {
                        self.inlines(&mut citation.prefix)?;
                        self.inlines(&mut citation.suffix)?;
                    }
                    self.inlines(children)?;
                }
                Inline::Str(_)
                | Inline::Code(..)
                | Inline::Space
                | Inline::SoftBreak
                | Inline::LineBreak
                | Inline::Math(..)
                | Inline::RawInline(..) => {}
            }
        }
        Ok(())
    }
}

/// Give the citations directly inside a note the note's number.
fn renumber_note(blocks: &mut [Block], number: i64) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                inlines::renumber_citations(inlines, number);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    inlines::renumber_citations(line, number);
                }
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => renumber_note(inner, number),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    renumber_note(item, number);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    inlines::renumber_citations(term, number);
                    for definition in definitions {
                        renumber_note(definition, number);
                    }
                }
            }
            _ => {}
        }
    }
}
