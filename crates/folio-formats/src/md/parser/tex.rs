//! Raw TeX recognition and expansion of macros defined in the document.
use super::macros::{definition_length, is_definition, needs_definition};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Commands that end a paragraph wherever they appear.
const BLOCK_COMMANDS: &[&str] = &[
    "ExplSyntaxOff",
    "ExplSyntaxOn",
    "ProcessKeyOptions",
    "addbibresource",
    "addcontentsline",
    "address",
    "addtocontents",
    "addtocounter",
    "author",
    "bibliography",
    "bibliographystyle",
    "blockcquote",
    "blockquote",
    "caption",
    "centerline",
    "chapter",
    "closing",
    "date",
    "dedication",
    "documentclass",
    "endinput",
    "epigraph",
    "extratitle",
    "fancybreak",
    "foreignblockcquote",
    "foreignblockquote",
    "framesubtitle",
    "frametitle",
    "frontispiece",
    "graphicspath",
    "hrule",
    "hyperdef",
    "hyphenblockcquote",
    "hyphenblockquote",
    "ignore",
    "include",
    "inputminted",
    "item",
    "listoffigures",
    "listoftables",
    "lowertitleback",
    "lstinputlisting",
    "makeglossary",
    "makeindex",
    "maketitle",
    "markboth",
    "markleft",
    "markright",
    "minisec",
    "newcommand",
    "newenvironment",
    "newtheorem",
    "opening",
    "par",
    "paragraph",
    "parbox",
    "part",
    "pdfannot",
    "pdfstringdef",
    "pfbreak",
    "plainbreak",
    "providecommand",
    "publishers",
    "raggedright",
    "renewcommand",
    "renewenvironment",
    "rule",
    "section",
    "setdefaultlanguage",
    "setmainlanguage",
    "signature",
    "special",
    "strut",
    "subfile",
    "subject",
    "subparagraph",
    "subsection",
    "subsubsection",
    "subtitle",
    "theoremstyle",
    "title",
    "titlehead",
    "uppertitleback",
    "usepackage",
    "write",
];

/// Commands that form a block even when text follows on the same line.
const LEADING_COMMANDS: &[&str] = &[
    "clearpage",
    "expandableinput",
    "hspace",
    "hypertarget",
    "iftoggle",
    "input",
    "newpage",
    "newtoggle",
    "pagebreak",
    "togglefalse",
    "toggletrue",
    "vspace",
];

/// Commands that never form a block on their own.
const INLINE_COMMANDS: &[&str] = &[
    "BooleanFalse",
    "BooleanTrue",
    "Cref",
    "LaTeX",
    "P",
    "S",
    "TeX",
    "Verb",
    "aa",
    "ae",
    "autoref",
    "bf",
    "bfseries",
    "copyright",
    "cref",
    "dots",
    "em",
    "eqref",
    "euro",
    "footnotemark",
    "hbox",
    "i",
    "index",
    "it",
    "itshape",
    "j",
    "l",
    "label",
    "ldots",
    "lettrine",
    "lstinline",
    "mbox",
    "newline",
    "noindent",
    "o",
    "oe",
    "pounds",
    "ps",
    "ref",
    "rm",
    "scshape",
    "sl",
    "slash",
    "slshape",
    "ss",
    "textasciitilde",
    "textbackslash",
    "textregistered",
    "today",
    "tt",
    "ttfamily",
    "vbox",
    "verb",
    "vref",
];

/// A part of the arguments of a command, in the order in which Pandoc reads them.
#[derive(Clone, Copy)]
enum Part {
    /// A specification of slides in angle brackets, if there is one.
    Overlay,
    /// Any number of options in brackets and specifications of slides.
    Options,
    /// Options in brackets, once at most.
    Option(GroupText),
    /// The same, but not on the next line.
    SameLineOption(GroupText),
    /// The same, but the command is text if the brackets have no end.
    ClosedOption,
    /// Options in brackets that have to be there.
    RequiredOption,
    /// An argument in braces.
    Group(GroupText),
    /// An argument in braces, or a single character or command.
    Token(GroupText),
    /// An argument in braces, or a word, a character or a command without its
    /// arguments, if one follows. Braces need an end.
    RawToken,
    /// An argument in braces, or all the text that follows.
    Quantity,
    /// An argument in braces, or between two of the same character.
    Verbatim,
    /// The punctuation mark that ends a quotation, if there is one.
    Punctuation,
    /// A number, with its unit if it has one.
    Length,
    /// All parts so far, as often as they follow again.
    Repeat,
    /// An argument in braces, right after what comes before it.
    AdjacentGroup,
    /// An argument in braces, also after empty lines and comments.
    Branch,
    /// The blanks, the group or the character that comes next. A command that ends
    /// its paragraph or the braces around it is no text.
    Following,
    /// All text up to the end of a condition.
    Condition,
    /// Pandoc never reads this command here.
    Unreadable,
}

/// The commands that Pandoc knows to need arguments, by the parts of these. A
/// command is text if one of them is missing. No other command needs an argument.
#[rustfmt::skip]
const SIGNATURES: &[(&[Part], &[&str])] = &{
    use GroupText::{
        Address, Any, Citations, Formulas, Groups, Keys, Paragraphs, Prose, Settings,
    };
    use Part::*;
    [
        (&[Overlay, Group(Address)], &["nolinkurl", "url"]),
        (&[Overlay, Group(Any)], &["Ac", "Acf", "Acfp", "Acl", "Aclp", "Acp", "Acrfull", "Acrlong", "Acrshort", "Acs", "Acsp", "GLSdesc", "GLSdescplural", "Gls", "Glsdesc", "Glsdescplural", "Glspl", "ac", "acf", "acfp", "acl", "aclp", "acp", "acrfull", "acrlong", "acrshort", "acs", "acsp", "bibstring", "ensuremath", "gls", "glsdesc", "glsdescplural", "glspl", "newtoggle", "togglefalse", "toggletrue"]),
        (&[Group(Any)], &["fancybreak", "plainbreak", "theoremstyle", "write"]),
        (&[Options, Group(Any)], &["addbibresource", "ang", "bibliography", "documentclass", "num", "numlist"]),
        (&[Overlay, SameLineOption(Settings), Group(Any)], &["includegraphics", "includesvg"]),
        (&[SameLineOption(Settings), Group(Any)], &["lstinputlisting"]),
        (&[Option(Any), Group(Any)], &["setdefaultlanguage", "setmainlanguage"]),
        (&[Group(Any), Group(Any)], &["addtocounter"]),
        (&[SameLineOption(Settings), Group(Any), Group(Any)], &["inputminted"]),
        (&[Options, Group(Any), Options, Group(Any), Options], &["numrange"]),
        (&[Overlay, Group(Address), Token(Prose)], &["href"]),
        (&[Overlay, Group(Any), Token(Prose)], &["foreignlanguage", "hyperlink"]),
        (&[Options, Group(Any), Verbatim], &["mintinline"]),
        (&[Overlay, Group(Any), Token(Prose)], &["hypertarget"]),
        (&[Options, Group(Any), Token(Prose)], &["colorbox", "textcolor"]),
        (&[Overlay, Group(Any), Options, Token(Prose)], &["foreignquote", "hyphenquote"]),
        (&[Overlay, RequiredOption, Token(Prose)], &["hyperref"]),
        (&[Group(Any), ClosedOption, RawToken, ClosedOption], &["newtheorem"]),
        (&[Overlay, Option(Formulas), Option(Formulas), Group(Keys)], &["Autocite", "Cite", "Footcite", "Parencite", "Smartcite", "Textcite", "autocite", "cite", "citealp", "citealt", "citeauthor", "citep", "citet", "citeyear", "citeyearpar", "footcite", "footcitetext", "nocite", "parencite", "smartcite", "supercite", "textcite"]),
        (&[Overlay, Group(Any), Group(Any), Group(Any), Token(Prose)], &["hyperref"]),
        (&[Overlay, Option(Formulas), Option(Formulas), Group(Keys), Repeat], &["Autocites", "Cites", "Footcites", "Parencites", "Textcites", "autocites", "cites", "footcites", "footcitetexts", "parencites", "supercites", "textcites"]),
        (&[Overlay, Token(Prose)], &["NoCaseChange", "autocap", "emph", "hl", "mkbibbold", "mkbibbrackets", "mkbibemph", "mkbibitalic", "mkbibparens", "mkbibquote", "nhttfamily", "nohyphens", "pandocbounded", "sout", "st", "textbf", "textit", "textmd", "textnhtt", "textnormal", "textrm", "textsc", "textsf", "textsl", "textsubscript", "textsuperscript", "texttt", "textup", "ul", "uline", "underline"]),
        (&[Overlay, Option(Any), Token(Prose)], &["textgreek", "textlatin"]),
        (&[Overlay, SameLineOption(Settings), Token(Prose)], &["MakeLowercase", "MakeTextLowercase", "MakeTextUppercase", "MakeTitlecase", "MakeUppercase", "lowercase", "uppercase"]),
        (&[Options, Token(Prose)], &["address", "alert", "centerline", "closing", "date", "dedication", "enquote", "extratitle", "frontispiece", "lowertitleback", "opening", "publishers", "subject", "subtitle", "titlehead", "uppertitleback"]),
        (&[SameLineOption(Prose), Token(Prose)], &["caption"]),
        (&[Options, Token(Prose), Token(Prose)], &["rule"]),
        (&[Overlay, Token(Prose), Token(Prose)], &["texorpdfstring"]),
        (&[Options, Group(Prose)], &["chapter", "framesubtitle", "frametitle", "minisec", "paragraph", "part", "section", "subparagraph", "subsection", "subsubsection"]),
        (&[Options, Group(Paragraphs)], &["author", "footnote", "signature", "thanks", "title"]),
        (&[SameLineOption(Prose), SameLineOption(Prose), Group(Paragraphs), Punctuation], &["blockquote"]),
        (&[Overlay, SameLineOption(Any), Group(Paragraphs)], &["footnotetext"]),
        (&[Group(Paragraphs), Group(Paragraphs)], &["epigraph"]),
        (&[Options, Group(Any), Group(Paragraphs)], &["parbox"]),
        (&[Group(Any), SameLineOption(Prose), SameLineOption(Prose), Group(Paragraphs), Punctuation], &["foreignblockquote", "hyphenblockquote"]),
        (&[Option(Formulas), Group(Keys), SameLineOption(Prose), Group(Paragraphs), Punctuation], &["blockcquote"]),
        (&[Overlay, SameLineOption(Settings), Quantity], &["si", "unit"]),
        (&[Group(Any), Option(Any), Group(Keys), SameLineOption(Prose), Group(Paragraphs), Punctuation], &["foreignblockcquote", "hyphenblockcquote"]),
        (&[Options, Group(Any), SameLineOption(Any), SameLineOption(Any), Quantity], &["SI", "qty"]),
        (&[Overlay, SameLineOption(Settings), Group(Any), Quantity], &["SIlist", "qtylist"]),
        (&[Options, Group(Any), Options, Group(Any), Options, Quantity], &["SIrange", "qtyrange"]),
        (&[Length], &["hskip", "mskip", "vskip"]),
        (&[Group(Citations)], &["citetext"]),
        (&[Group(Groups)], &["graphicspath"]),
        (&[Condition], &["ifdim"]),
        (&[Overlay, AdjacentGroup, Branch, Branch, Following], &["iftoggle"]),
        (&[Unreadable], &["and"]),
    ]
};

/// What `\iftoggle` takes at the end of its paragraph, where it is a block.
const LAST_TOGGLE: &[Part] = &[
    Part::Overlay,
    Part::AdjacentGroup,
    Part::Branch,
    Part::Branch,
];

/// Commands that take one group at most, and need none.
const OPTIONAL_ARGUMENT: &[&str] = &[
    "dimeval",
    "fpeval",
    "include",
    "input",
    "inteval",
    "skipeval",
    "subfile",
    "usepackage",
];

/// Commands that stand for the value of their argument.
pub(super) const EVALUATIONS: &[&str] = &["dimeval", "fpeval", "inteval", "skipeval"];

/// Whether a value takes the place of the command `name` with this text after it.
fn is_evaluated(name: &str, text: &str) -> bool {
    EVALUATIONS.contains(&name) && text[skip_spaces(text, 0)..].starts_with('{')
}

/// Commands that stand for an opening or a closing brace in text.
const OPENING_COMMANDS: &[&str] = &["begingroup", "bgroup"];
const CLOSING_COMMANDS: &[&str] = &["egroup", "endgroup"];

/// Commands that change how the text after them is read, which belongs to them.
const PREFIXES: &[&str] = &["expandafter", "xspace"];

/// Commands that form a block if their last argument can be read as blocks only.
const BLOCK_FORMS: &[(&[Part], &[&str])] = &[
    (
        &[
            Part::Overlay,
            Part::Group(GroupText::Any),
            Part::Group(GroupText::Paragraphs),
        ],
        &["hypertarget"],
    ),
    (
        &[
            Part::Options,
            Part::Group(GroupText::Any),
            Part::Group(GroupText::Paragraphs),
        ],
        &["colorbox", "textcolor"],
    ),
];

fn block_form(name: &str) -> Option<&'static [Part]> {
    let form = BLOCK_FORMS.iter().find(|(_, names)| names.contains(&name));
    form.map(|(parts, _)| *parts)
}

/// Commands that are text without an argument in Org.
const ORG_SIGNATURES: &[(&[Part], &[&str])] = &[
    (
        &[Part::Overlay, Part::Group(GroupText::Any)],
        &["Cref", "autoref", "cref", "eqref", "label", "ref", "vref"],
    ),
    (
        &[Part::Options, Part::Group(GroupText::Any)],
        &["expandableinput", "input"],
    ),
    (&[Part::Token(GroupText::Prose)], &["mbox"]),
];

/// Commands that switch the font for the text after them, which belongs to them.
const FONT_SWITCHES: &[&str] = &[
    "bf", "bfseries", "em", "it", "itshape", "rm", "scshape", "sl", "slshape", "tt", "ttfamily",
];

/// Commands that take only options.
const OPTION_COMMANDS: &[&str] = &["ProcessKeyOptions", "item", "par"];

/// Commands that a label can follow, which belongs to them.
const LABELED_COMMANDS: &[&str] = &[
    "caption",
    "chapter",
    "framesubtitle",
    "frametitle",
    "minisec",
    "paragraph",
    "part",
    "section",
    "subparagraph",
    "subsection",
    "subsubsection",
];

/// Commands that set an accent on the character after them, if there is one.
const ACCENTS: &[&str] = &[
    "G",
    "H",
    "U",
    "b",
    "c",
    "d",
    "f",
    "h",
    "k",
    "newtie",
    "r",
    "t",
    "textcircled",
    "textogonekcentered",
    "u",
    "v",
];

/// Commands that take everything up to the next use of the character after them.
const VERBATIM_COMMANDS: &[&str] = &["Verb", "lstinline", "verb"];

/// Font-size and fill switches take no argument, so a group after one is text.
const SWITCHES: &[&str] = &[
    "BooleanFalse",
    "BooleanTrue",
    "ExplSyntaxOff",
    "ExplSyntaxOn",
    "Huge",
    "LARGE",
    "Large",
    "footnotemark",
    "footnotesize",
    "hfil",
    "hfill",
    "hfilneg",
    "hrule",
    "huge",
    "large",
    "newline",
    "normalsize",
    "par",
    "pfbreak",
    "ps",
    "raggedright",
    "scriptsize",
    "small",
    "strut",
    "tiny",
    "today",
    "vfil",
    "vfill",
    "vfilneg",
];

/// Units of a length in TeX.
const UNITS: &[&str] = &[
    "bp", "cc", "cm", "dd", "em", "ex", "in", "mm", "mu", "pc", "pt", "px", "sp",
];

/// Whether `name` is in one of the longer lists above, which are sorted. A group is
/// searched for from each brace before it, so this has to be fast.
fn is_listed(names: &[&str], name: &str) -> bool {
    names.binary_search(&name).is_ok()
}

/// The signatures of a command. There is more than one if it has several forms.
fn signatures(name: &str) -> &'static [&'static [Part]] {
    static BY_NAME: OnceLock<HashMap<&str, Vec<&'static [Part]>>> = OnceLock::new();
    let by_name = BY_NAME.get_or_init(|| {
        let mut by_name: HashMap<_, Vec<_>> = HashMap::new();
        for (parts, names) in SIGNATURES {
            for name in *names {
                by_name.entry(*name).or_default().push(*parts);
            }
        }
        by_name
    });
    by_name.get(name).map_or(&[], Vec::as_slice)
}

fn needs_argument(name: &str) -> bool {
    !signatures(name).is_empty()
}

/// What the argument of a command holds if a single character can stand for it.
fn only_token(name: &str) -> Option<GroupText> {
    let parts = signatures(name).first()?;
    let mut needed = parts.iter().filter(|part| part.is_needed());
    match (needed.next(), needed.next()) {
        (Some(Part::Token(holds)), None) => Some(*holds),
        (Some(Part::Quantity), None) => Some(GroupText::Unit),
        _ => None,
    }
}

/// Whether the braces after a command hold text, which TeX goes on reading.
pub(super) fn reads_argument(name: &str) -> bool {
    signatures(name)
        .iter()
        .copied()
        .flatten()
        .any(|part| part.is_read())
        || is_listed(SWITCHES, name)
        || is_listed(FONT_SWITCHES, name)
        || is_listed(ACCENTS, name)
        || crate::latex::is_symbol(name)
}

/// Whether there is a citation in this text, outside of its groups.
fn cites(text: &str) -> bool {
    let mut depth = 0_usize;
    let mut at = 0;
    while let Some(offset) = text[at..].find(['\\', '{', '}']) {
        at += offset;
        match text.as_bytes()[at] {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            _ if depth == 0
                && command(&text[at..]).is_some_and(|(name, _)| {
                    name != "nocite"
                        && signatures(name)
                            .iter()
                            .copied()
                            .flatten()
                            .any(|part| matches!(part, Part::Group(GroupText::Keys)))
                        && !is_listed(BLOCK_COMMANDS, name)
                }) =>
            {
                return true;
            }
            _ => at += text[at + 1..].chars().next().map_or(0, char::len_utf8),
        }
        at += 1;
    }
    false
}

/// The end of a command such as `\\verb` at the start of `text`.
pub(super) fn verbatim_command(text: &str) -> Option<usize> {
    let (name, length) = command(text).filter(|(name, _)| VERBATIM_COMMANDS.contains(name))?;
    Groups::new(text).verbatim(name, length)
}

/// Whether empty braces after a command only end its name.
pub(crate) fn stands_alone(name: &str) -> bool {
    is_listed(SWITCHES, name) || crate::latex::is_symbol(name)
}

/// Whether a number or a length can be the first argument of a command. It cannot
/// if the command needs an argument or stands for a character of text.
fn takes_number(name: &str) -> bool {
    !needs_argument(name) && !is_listed(SWITCHES, name) && !crate::latex::is_symbol(name)
}

/// The length of the number at the start of `text`, with its unit.
fn number(text: &str) -> Option<usize> {
    let digits = |at: usize| {
        let rest = &text[at..];
        at + rest.len()
            - rest
                .trim_start_matches(|ch: char| ch.is_ascii_digit())
                .len()
    };
    let sign = usize::from(text.starts_with('='));
    let sign = sign + usize::from(text[sign..].starts_with('-'));
    let whole = digits(sign);
    let point = whole + usize::from(text[whole..].starts_with('.'));
    let fraction = digits(point);
    if whole == sign && fraction == point {
        return None;
    }
    let unit = UNITS
        .iter()
        .find(|unit| text[fraction..].starts_with(*unit));
    let end = match unit {
        Some(unit) => fraction + unit.len(),
        // Pandoc gives up a number with a letter after its full stop.
        None if fraction == point && text[point..].starts_with(char::is_alphabetic) => {
            return None;
        }
        // Without digits after it, a full stop ends the sentence.
        None if fraction == point => whole,
        None => fraction,
    };
    (!text[end..].starts_with(char::is_alphanumeric)).then_some(end)
}

/// The place after spaces and line ends, also if they make empty lines.
fn skip_blank_lines(text: &str, mut at: usize) -> usize {
    while let Some(b' ' | b'\t' | b'\n') = text.as_bytes().get(at) {
        at += 1;
    }
    at
}

pub(super) fn skip_spaces(text: &str, mut at: usize) -> usize {
    while let Some(b' ' | b'\t') = text.as_bytes().get(at) {
        at += 1;
    }
    at
}

/// Groups nested deeper than this are not read as one. Every group that is not
/// closed is searched from again, so without a limit the time for them would grow
/// with the square of their number.
const MAX_GROUP_DEPTH: usize = 256;

/// Commands that are the argument of each other without braces, for the same
/// reason.
const MAX_COMMAND_DEPTH: usize = 32;

/// Length of a balanced `open`...`close` group without a blank line at the start
/// of `text`.
pub(super) fn group(text: &str, open: char, close: char) -> Option<usize> {
    balanced(text, open, close, GroupText::Lines)
}

/// The same for the text of a macro, in which empty lines can be.
pub(super) fn body_group(text: &str) -> Option<usize> {
    balanced(text, '{', '}', GroupText::Any)
}

/// What the text of a group can hold.
#[derive(Clone, Copy, Eq, PartialEq)]
enum GroupText {
    /// An address, in which a percent sign starts no comment.
    Address,
    /// Anything: Pandoc does not read the argument of an unknown command.
    Any,
    /// Anything but a blank line.
    Lines,
    /// Citation keys with commas between them.
    Keys,
    /// Text that Pandoc reads as inlines: no blank line and no block.
    Prose,
    /// The same, but it can hold blank lines.
    Unit,
    /// Text that Pandoc reads as blocks.
    Paragraphs,
    /// Anything, if each formula in it has an end.
    Formulas,
    /// Keys, some with a value after an equals sign, and commas between them.
    Settings,
    /// Nothing but groups.
    Groups,
    /// Text like prose with a citation in it, outside of other groups.
    Citations,
}

impl GroupText {
    fn is_read(self) -> bool {
        !matches!(
            self,
            Self::Address | Self::Any | Self::Lines | Self::Formulas | Self::Settings
        )
    }
}

impl Part {
    /// Whether a command is text without this part.
    fn is_needed(self) -> bool {
        !matches!(
            self,
            Self::Overlay
                | Self::Options
                | Self::Option(_)
                | Self::SameLineOption(_)
                | Self::RawToken
                | Self::Punctuation
                | Self::Repeat
        )
    }

    /// Whether this part is text, which TeX goes on reading.
    fn is_read(self) -> bool {
        match self {
            Self::Group(holds) | Self::Token(holds) => holds.is_read(),
            Self::Quantity => true,
            _ => false,
        }
    }
}

fn balanced(text: &str, open: char, close: char, holds: GroupText) -> Option<usize> {
    Groups::new(text).balanced(0, open, close, holds)
}

/// How many searches for the end of an environment can go in vain through the
/// same text. Each of them can take all of it.
const MAX_REPEATED_SEARCHES: usize = 256;

/// What the searches for the ends of environments found in one text.
#[derive(Default)]
pub(super) struct EnvironmentSearches {
    /// Where the last end with each name in braces is.
    last_ends: HashMap<String, usize>,
    /// Where the last `\fi` is.
    last_condition_end: Option<usize>,
    searched_to: Cell<usize>,
    repeated: Cell<usize>,
    /// Where the last arguments are that a paragraph cannot hold. The same command
    /// is tried as a block next.
    unread_at: Cell<Option<usize>>,
}

impl EnvironmentSearches {
    pub(super) fn new(text: &str) -> Self {
        let last_ends = text
            .match_indices("\\end{")
            .filter_map(|(at, mark)| {
                let name = at + mark.len() - 1;
                let bytes = text.as_bytes()[name..].iter().take(MAX_NAME_LENGTH);
                let length = bytes.clone().position(|byte| *byte == b'}')? + 1;
                Some((text[name..name + length].to_owned(), at))
            })
            .collect();
        Self {
            last_ends,
            last_condition_end: text.rfind("\\fi"),
            ..Self::default()
        }
    }

    fn can_start(&self, name: &str, at: usize) -> bool {
        self.last_ends.get(name).is_some_and(|end| *end > at)
            && (at >= self.searched_to.get() || self.repeated.get() < MAX_REPEATED_SEARCHES)
    }

    fn fail(&self, start: usize, end: usize) {
        let is_repeated = start < self.searched_to.get();
        let repeated = if is_repeated { self.repeated.get() } else { 0 };
        self.repeated.set(repeated + 1);
        self.searched_to.set(self.searched_to.get().max(end));
    }
}

/// Bytes of the name of an environment with its braces.
const MAX_NAME_LENGTH: usize = 256;

/// The searches in a text that goes on at `from`.
#[derive(Clone, Copy)]
pub(super) struct SearchesFrom<'a> {
    pub searches: &'a EnvironmentSearches,
    pub from: usize,
}

/// The reader that a command is for, since Pandoc reads some differently for each.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Dialect {
    /// Here Pandoc repeats the text after a percent sign in an address. The command
    /// stays text instead.
    Markdown,
    Textile,
    /// References need their argument.
    Org,
}

/// Finds where groups end, in one pass. Positions are offsets in `text`.
pub(super) struct Groups<'a> {
    text: &'a str,
    searches: Option<SearchesFrom<'a>>,
    dialect: Dialect,
    /// Groups open around the current place.
    depth: usize,
    /// Commands without braces around the current place.
    commands: usize,
    /// Braces that open no group, as in a comment, and those of groups that were
    /// tried in vain. They count against [`MAX_GROUP_DEPTH`] too, since the
    /// search can start again at each of them.
    skipped: usize,
}

impl<'a> Groups<'a> {
    pub(super) fn new(text: &'a str) -> Self {
        Self {
            text,
            searches: None,
            dialect: Dialect::Markdown,
            depth: 0,
            commands: 0,
            skipped: 0,
        }
    }

    fn within(text: &'a str, searches: Option<SearchesFrom<'a>>) -> Self {
        Self {
            searches,
            ..Self::new(text)
        }
    }

    fn at(&self, at: usize) -> Option<char> {
        self.text[at..].chars().next()
    }

    /// The place after the backslash at `at` and the character that it escapes.
    fn after_escape(&self, at: usize) -> usize {
        at + 1 + self.at(at + 1).map_or(0, char::len_utf8)
    }

    fn enter(&mut self) -> Option<()> {
        self.depth += 1;
        (self.depth <= MAX_GROUP_DEPTH).then_some(())
    }

    /// Pass over `length` bytes in which braces have no meaning.
    fn skip(&mut self, at: usize, length: usize) -> Option<usize> {
        let end = at + length;
        for byte in self.text[at..end].bytes() {
            if byte == b'{' {
                self.skipped += 1;
                if self.skipped > MAX_GROUP_DEPTH {
                    return None;
                }
            }
        }
        Some(end)
    }

    /// The end of the line with the comment at `at`.
    fn comment(&mut self, at: usize) -> Option<usize> {
        let length = self.text[at..].find('\n')?;
        self.skip(at, length)
    }

    /// The end of what `read` finds. If it finds nothing, the groups that it went
    /// into count as skipped.
    fn attempt(&mut self, read: impl FnOnce(&mut Self) -> Option<usize>) -> Option<usize> {
        let depth = self.depth;
        let end = read(self);
        if end.is_none() {
            self.skipped += self.depth - depth;
            self.depth = depth;
        }
        end
    }

    /// The end of the group at `at`.
    fn group(&mut self, at: usize, holds: GroupText) -> Option<usize> {
        if !self.text[at..].starts_with('{') {
            return None;
        }
        match holds {
            GroupText::Any
            | GroupText::Lines
            | GroupText::Address
            | GroupText::Formulas
            | GroupText::Settings => self.balanced(at, '{', '}', holds),
            GroupText::Keys => self.keys(at + 1),
            GroupText::Groups => {
                self.enter()?;
                let mut next = self.skip_to_token(at + 1);
                while !self.text[next..].starts_with('}') {
                    let end = self.group(next, GroupText::Any)?;
                    next = self.skip_to_token(end);
                }
                self.depth -= 1;
                Some(next + 1)
            }
            GroupText::Citations => {
                let end = self.group(at, GroupText::Prose)?;
                cites(&self.text[at + 1..end - 1]).then_some(end)
            }
            GroupText::Prose | GroupText::Unit | GroupText::Paragraphs => {
                self.enter()?;
                let end = self.inlines(at + 1, '}', holds)?;
                self.depth -= 1;
                Some(end)
            }
        }
    }

    fn balanced(
        &mut self,
        mut at: usize,
        open: char,
        close: char,
        holds: GroupText,
    ) -> Option<usize> {
        if !self.text[at..].starts_with(open) {
            return None;
        }
        let around = self.depth;
        let mut blank = false;
        while let Some(ch) = self.at(at) {
            match ch {
                '\\' => {
                    at = self.after_escape(at);
                    blank = false;
                    continue;
                }
                '%' if holds != GroupText::Address || self.dialect == Dialect::Markdown => {
                    at = self.comment(at)?;
                    blank = false;
                    continue;
                }
                '\n' if blank && holds == GroupText::Lines => return None,
                '\n' => blank = true,
                // A bracket within braces does not close options.
                '{' if open == '[' => {
                    let end = self.attempt(|groups| groups.group(at, GroupText::Any));
                    if self.skipped > MAX_GROUP_DEPTH {
                        return None;
                    }
                    at = end.unwrap_or(at + 1);
                    blank = false;
                    continue;
                }
                // The first bracket closes options, whatever opened inside them.
                '[' if open == '[' && self.depth > around => {
                    self.skipped += 1;
                    if self.skipped > MAX_GROUP_DEPTH {
                        return None;
                    }
                }
                _ if ch == open => self.enter()?,
                _ if ch == close => {
                    self.depth -= 1;
                    if self.depth == around {
                        return Some(at + ch.len_utf8());
                    }
                }
                _ => {}
            }
            if !super::scan::is_space(ch) {
                blank = false;
            }
            at += ch.len_utf8();
        }
        None
    }

    /// The end of a list of citation keys that starts at `at`. Only its last key
    /// can be empty.
    fn keys(&mut self, mut at: usize) -> Option<usize> {
        if self.text[at..].starts_with('}') {
            return Some(at + 1);
        }
        let mut has_key = false;
        let mut key_is_empty = true;
        let mut blank = false;
        while let Some(ch) = self.at(at) {
            match ch {
                '}' => return has_key.then_some(at + 1),
                '%' => {
                    at = self.comment(at)?;
                    blank = false;
                    continue;
                }
                '\n' if blank => return None,
                '\n' => blank = true,
                ' ' | '\t' => {}
                ',' if key_is_empty => return None,
                ',' => {
                    key_is_empty = true;
                    blank = false;
                }
                '"' | '#' | '$' | '<' | '>' | '\\' | '^' | '{' | '|' | '~' => return None,
                _ if ch.is_ascii() || ch.is_alphanumeric() => {
                    has_key = true;
                    key_is_empty = false;
                    blank = false;
                }
                _ => return None,
            }
            at += ch.len_utf8();
        }
        None
    }

    /// The place after the brace or bracket that ends the text from `at` on.
    fn inlines(&mut self, mut at: usize, close: char, holds: GroupText) -> Option<usize> {
        let mut blank = false;
        while let Some(ch) = self.at(at) {
            at = match ch {
                _ if ch == close => return Some(at + 1),
                '}' => return None,
                '{' => self.group(at, holds)?,
                '%' => self.comment(at)?,
                '$' => self.dollar_math(at)?,
                '\\' => match command(&self.text[at..]) {
                    Some((name, length)) if CLOSING_COMMANDS.contains(&name) => {
                        let end = skip_spaces(self.text, at + length);
                        return (close == '}').then_some(end);
                    }
                    _ => self.control(at, holds)?,
                },
                // A parameter exists only in a definition.
                '#' if self.text[at + 1..].starts_with(|ch: char| ch.is_ascii_digit()) => {
                    return None;
                }
                '\n' if blank && holds == GroupText::Prose => return None,
                _ => at + ch.len_utf8(),
            };
            blank = ch == '\n' || (blank && super::scan::is_space(ch));
        }
        None
    }

    fn dollar_math(&mut self, at: usize) -> Option<usize> {
        if !self.text[at + 1..].starts_with('$') {
            return self.math(at + 1, "$");
        }
        let display = self.attempt(|groups| groups.math(at + 2, "$$"));
        // Without an end, two dollar signs are an empty formula.
        display.or_else(|| (self.skipped <= MAX_GROUP_DEPTH).then_some(at + 2))
    }

    /// The end of a formula up to the dollar signs `mark` outside its groups.
    fn math(&mut self, mut at: usize, mark: &str) -> Option<usize> {
        let around = self.depth;
        while let Some(ch) = self.at(at) {
            at = match ch {
                '\\' => self.after_escape(at),
                '%' => self.comment(at)?,
                '$' if self.depth == around => {
                    return self.text[at..].starts_with(mark).then_some(at + mark.len());
                }
                '{' => {
                    self.enter()?;
                    at + 1
                }
                '}' if self.depth == around => return None,
                '}' => {
                    self.depth -= 1;
                    at + 1
                }
                _ => at + ch.len_utf8(),
            };
        }
        None
    }

    /// The end of a formula up to `\)` or `\]`, whatever its braces.
    fn delimited_math(&mut self, mut at: usize, close: &str) -> Option<usize> {
        loop {
            let length = self.text[at..].find(['\\', '%'])?;
            at = self.skip(at, length)?;
            if self.text[at..].starts_with('%') {
                at = self.comment(at)?;
            } else if self.text[at..].starts_with(close) {
                return Some(at + close.len());
            } else {
                at = self.after_escape(at);
            }
        }
    }

    /// The end of `\begin{name}...\end{name}`, whose text is not read.
    fn environment(&mut self, at: usize) -> Option<usize> {
        let name_start = at + "\\begin".len();
        let name_end = self.balanced(name_start, '{', '}', GroupText::Lines)?;
        let name = &self.text[name_start..name_end];
        let Some(SearchesFrom { searches, from }) = self.searches else {
            return self.environment_end(name, name_end).0;
        };
        if !searches.can_start(name, from + at) {
            return None;
        }
        let (end, searched_to) = self.environment_end(name, name_end);
        if end.is_none() {
            searches.fail(from + at, from + searched_to);
        }
        end
    }

    /// The end of the environment `name` with the text from `at` on, and how far
    /// the search for it went.
    fn environment_end(&mut self, name: &str, mut at: usize) -> (Option<usize>, usize) {
        let around = self.depth;
        let mut open = 1usize;
        // Where it ends if too few ends follow for those inside it.
        let mut first = None;
        while let Some(ch) = self.at(at) {
            let rest = &self.text[at..];
            at = match ch {
                '\\' if rest[1..]
                    .strip_prefix("end")
                    .is_some_and(|rest| rest.starts_with(name)) =>
                {
                    open -= 1;
                    let end = at + "\\end".len() + name.len();
                    if self.depth != around {
                        return (None, end);
                    }
                    if open == 0 {
                        return (Some(end), end);
                    }
                    first = first.or(Some(end));
                    end
                }
                '\\' if rest[1..]
                    .strip_prefix("begin")
                    .is_some_and(|rest| rest.starts_with(name)) =>
                {
                    open += 1;
                    at + "\\begin".len() + name.len()
                }
                '\\' => self.after_escape(at),
                '{' => {
                    if self.enter().is_none() {
                        return (None, at);
                    }
                    at + 1
                }
                '}' if self.depth == around => return (first, at),
                '}' => {
                    self.depth -= 1;
                    at + 1
                }
                _ => at + ch.len_utf8(),
            };
        }
        (first.filter(|_| self.depth == around), at)
    }

    /// The end of the text between two of the same character on one line, which
    /// follows the name of a command.
    fn verbatim(&mut self, name: &str, at: usize) -> Option<usize> {
        let mut start = skip_spaces(self.text, self.after_star(at));
        start = self.overlay(start).unwrap_or(start);
        if name == "lstinline" {
            if let Some(end) = self.option(start, GroupText::Settings) {
                start = self.skip_comments(end);
            }
            if self.text[start..].starts_with('{') {
                return self.code_group(start);
            }
        }
        self.between_marks(start)
    }

    /// The end of the code at the brace `at`, which ends at the first closing one.
    fn code_group(&mut self, mut at: usize) -> Option<usize> {
        at += 1;
        loop {
            at += self.text[at..].find(['%', '{', '}'])?;
            at = match self.text.as_bytes()[at] {
                b'}' => return Some(at + 1),
                b'%' => self.comment(at)?,
                _ => self.skip(at, 1)?,
            };
        }
    }

    /// The end of the text between two of the character at `start`.
    fn between_marks(&mut self, start: usize) -> Option<usize> {
        let mark = self
            .at(start)
            .filter(|ch| !matches!(ch, ' ' | '\t' | '\n' | '%' | '\\') && !ch.is_alphabetic())?;
        let start = start + mark.len_utf8();
        let length = self.text[start..].find([mark, '\n', '%'])?;
        let end = self.skip(start, length)?;
        self.text[end..]
            .starts_with(mark)
            .then_some(end + mark.len_utf8())
    }

    /// The end of the control sequence at `at` in text. If Pandoc cannot read it
    /// there, the text around it has no end either.
    fn control(&mut self, at: usize, holds: GroupText) -> Option<usize> {
        let rest = &self.text[at..];
        let Some((name, length)) = command(rest) else {
            return match rest[1..].chars().next() {
                Some('(') => self.delimited_math(at + 2, "\\)"),
                Some('[') => self.delimited_math(at + 2, "\\]"),
                // This line break takes in the empty lines after it.
                Some('\\') => Some(skip_blank_lines(self.text, at + 2)),
                // The line end counts for an empty line.
                Some('\n') => Some(at + 1),
                _ => Some(self.after_escape(at)),
            };
        };
        let end = at + length;
        match name {
            "begin" if holds == GroupText::Paragraphs || is_math_environment(rest) => {
                return self.environment(at);
            }
            "begin" | "end" => return None,
            _ if is_definition(name) => {
                let end = definition_length(rest).map(|used| at + used);
                if end.is_some() || needs_definition(name) {
                    return end;
                }
            }
            // Outside a group, a label needs its argument.
            "label" => return Some(self.optional_group(end)),
            _ => {}
        }
        if PREFIXES.contains(&name) {
            return Some(end);
        }
        if OPENING_COMMANDS.contains(&name) {
            return self.opened_group(end, holds);
        }
        if CLOSING_COMMANDS.contains(&name) {
            return None;
        }
        if VERBATIM_COMMANDS.contains(&name) {
            return self.verbatim(name, end);
        }
        if holds != GroupText::Paragraphs && is_listed(BLOCK_COMMANDS, name) {
            return None;
        }
        if is_listed(SWITCHES, name)
            || is_listed(FONT_SWITCHES, name)
            || is_listed(ACCENTS, name)
            || crate::latex::is_symbol(name)
        {
            return Some(end);
        }
        if let Some(holds) = only_token(name) {
            // In text a single character can be the argument, and options are read
            // like the text around them.
            let next = end + self.text[end..].find(|ch: char| !super::scan::is_space(ch))?;
            return match self.at(next)? {
                '}' => None,
                '{' => self.group(next, holds),
                _ => Some(next),
            };
        }
        if holds == GroupText::Paragraphs
            && let Some(parts) = block_form(name)
        {
            let start = skip_spaces(self.text, self.after_star(end));
            return self.signed(parts, start);
        }
        let start = self.after_star(end);
        let parsed = self.invocation(name, start).map(|parsed| parsed.end);
        if name == "iftoggle" && holds == GroupText::Paragraphs {
            return parsed.or_else(|| self.last_toggle(start));
        }
        parsed
    }

    /// The end of an `\iftoggle` at the end of its line, whose name ends at `at`.
    fn last_toggle(&mut self, at: usize) -> Option<usize> {
        let start = skip_spaces(self.text, at);
        let end = self.attempt(|reader| reader.signed(LAST_TOGGLE, start))?;
        self.text[end..].starts_with('\n').then_some(end)
    }

    /// The place after the star of the command whose name ends at `at`, if it has
    /// one. Spaces can come before it.
    pub(super) fn after_star(&self, at: usize) -> usize {
        let next = skip_spaces(self.text, at);
        if self.text[next..].starts_with('*') {
            next + 1
        } else {
            at
        }
    }

    fn optional_group(&mut self, at: usize) -> usize {
        let next = skip_spaces(self.text, at);
        self.attempt(|groups| groups.group(next, GroupText::Any))
            .unwrap_or(at)
    }

    /// The end of the accent whose name, with its star, ends at `end`.
    fn accent(&mut self, end: usize) -> usize {
        let next = self.skip_to_token(self.overlay(end).unwrap_or(end));
        let argument = self.attempt(|groups| groups.group(next, GroupText::Prose));
        argument.or_else(|| self.token(next)).unwrap_or(end)
    }

    /// The end of the text that belongs to a font switch: all up to a blank line,
    /// a block or something that cannot be read. A formula without an end leaves
    /// the switch itself unread.
    fn switched_text(&mut self, mut at: usize) -> Option<usize> {
        while let Some(ch) = self.at(at) {
            let end = match ch {
                '}' => None,
                '#' if self.text[at + 1..].starts_with(|ch: char| ch.is_ascii_digit()) => None,
                '{' => self.attempt(|groups| groups.group(at, GroupText::Prose)),
                '\\' => match command(&self.text[at..]) {
                    // No group is open here that this could close.
                    Some((name, length)) if CLOSING_COMMANDS.contains(&name) => Some(at + length),
                    _ => self.attempt(|groups| groups.control(at, GroupText::Prose)),
                },
                '$' => Some(self.dollar_math(at)?),
                '%' => self.comment(at).or(Some(self.text.len())),
                '\n' => {
                    let next = skip_spaces(self.text, at + 1);
                    (!matches!(self.at(next), None | Some('\n'))).then_some(next)
                }
                _ => Some(at + ch.len_utf8()),
            };
            match end {
                Some(end) if self.skipped <= MAX_GROUP_DEPTH => at = end,
                _ => break,
            }
        }
        Some(at)
    }

    /// The place after spaces and at most one line end.
    fn skip_line_end(&self, at: usize) -> usize {
        let line_end = skip_spaces(self.text, at);
        if !self.text[line_end..].starts_with('\n') {
            return line_end;
        }
        let next = skip_spaces(self.text, line_end + 1);
        if matches!(self.at(next), None | Some('\n')) {
            at
        } else {
            next
        }
    }

    /// The end of an argument without braces: a character, or a command with the
    /// arguments and spaces that belong to it.
    fn token(&mut self, at: usize) -> Option<usize> {
        match self.at(at)? {
            '\\' if self.commands == MAX_COMMAND_DEPTH => None,
            '\\' => {
                self.commands += 1;
                let end = self.attempt(|groups| match command(&groups.text[at..]) {
                    Some(("begin" | "end", _)) | None => groups.control(at, GroupText::Prose),
                    Some((name, _)) if is_definition(name) => groups.control(at, GroupText::Prose),
                    Some(_) => groups.inline_invocation(at).map(|parsed| parsed.end),
                });
                self.commands -= 1;
                let end = end?;
                // The space after a line break goes with it.
                let options = if self.text[at..].starts_with("\\\\") {
                    self.attempt(|groups| groups.balanced(end, '[', ']', GroupText::Lines))
                } else {
                    None
                };
                Some(options.map_or(end, |options| self.skip_line_end(options)))
            }
            '\n' | '#' | '$' | '%' | '&' | '^' | '_' | '{' | '}' | '~' => None,
            ch => Some(at + ch.len_utf8()),
        }
    }

    /// The end of the quantity or unit from `at` on, which has no braces: all up
    /// to something that cannot be read, also after empty lines.
    fn quantity(&mut self, mut at: usize) -> Option<usize> {
        // Where the text ends, and where it ended before its last word or sign.
        let mut last = None;
        let mut before = None;
        let mut previous = ' ';
        while let Some(ch) = self.at(at) {
            let end = match ch {
                '}' | '$' | '&' | '#' => None,
                '{' => self.attempt(|groups| groups.group(at, GroupText::Unit)),
                '\\' => self.attempt(|groups| groups.control(at, GroupText::Unit)),
                '%' => self.comment(at),
                // A script belongs to the word or the command before it.
                '_' | '^' => {
                    let is_repeated = self.text[at + 1..].starts_with(['_', '^']);
                    let has_base = previous.is_alphanumeric() || previous == '\\';
                    if is_repeated || !has_base {
                        let has_lost_base = !matches!(previous, ' ' | '{');
                        return if has_lost_base { before } else { last };
                    }
                    Some(at + 1)
                }
                _ => Some(at + ch.len_utf8()),
            };
            match end {
                Some(end) if self.skipped <= MAX_GROUP_DEPTH => at = end,
                _ => break,
            }
            if super::scan::is_space(ch) {
                previous = ' ';
                continue;
            }
            // These belong to the quantity only if more of it follows.
            if matches!(ch, '.' | '~' | '%') {
                before = last;
                previous = ch;
                continue;
            }
            if !(ch.is_alphanumeric() && previous.is_alphanumeric()) {
                before = last;
            }
            last = Some(at);
            previous = if matches!(ch, '_' | '^') { 'a' } else { ch };
        }
        last
    }

    /// The end of a specification of slides in angle brackets.
    fn overlay(&self, at: usize) -> Option<usize> {
        let text = self.text[at..].strip_prefix('<')?;
        let length =
            text.find(|ch: char| !ch.is_ascii_alphanumeric() && !" +-,@|:".contains(ch))?;
        let is_tag = text[..length]
            .bytes()
            .all(|byte| byte.is_ascii_alphabetic());
        (text[length..].starts_with('>') && !is_tag).then_some(at + length + 2)
    }

    /// The place after spaces, comments and line ends, but no empty line.
    fn skip_comments(&self, at: usize) -> usize {
        if !matches!(
            self.text.as_bytes().get(at),
            Some(b' ' | b'\t' | b'\n' | b'%')
        ) {
            return at;
        }
        let mut next = self.skip_line_end(at);
        while self.text[next..].starts_with('%')
            && let Some(length) = self.text[next..].find('\n')
        {
            next = self.skip_line_end(next + length);
        }
        next
    }

    /// The place after blanks, empty lines and comments.
    fn skip_to_token(&self, at: usize) -> usize {
        let mut next = skip_blank_lines(self.text, at);
        while self.text[next..].starts_with('%')
            && let Some(length) = self.text[next..].find('\n')
        {
            next = skip_blank_lines(self.text, next + length);
        }
        next
    }

    /// The end of the options at `at`.
    fn option(&mut self, at: usize, holds: GroupText) -> Option<usize> {
        self.attempt(|reader| match holds {
            GroupText::Prose if reader.text[at..].starts_with('[') => {
                reader.inlines(at + 1, ']', holds)
            }
            GroupText::Settings => reader.settings(at),
            GroupText::Formulas => {
                let end = reader.balanced(at, '[', ']', GroupText::Any)?;
                let dollars = reader.text[at..end].replace("\\$", "").matches('$').count();
                (dollars % 2 == 0).then_some(end)
            }
            _ => reader.balanced(at, '[', ']', holds),
        })
    }

    /// The end of the settings in brackets at `at`.
    fn settings(&mut self, at: usize) -> Option<usize> {
        let mut at = at + self.text[at..].strip_prefix('[').map(|_| 1)?;
        if self.text[at..].starts_with(']') {
            return Some(at + 1);
        }
        loop {
            at = self.skip_comments(at);
            let start = at;
            // The words of a key can be on several lines.
            while let Some(ch) = self.at(at)
                && (ch.is_alphanumeric() || matches!(ch, '-' | '_'))
            {
                at = self.skip_comments(at + ch.len_utf8());
            }
            if at == start {
                return None;
            }
            if self.text[at..].starts_with('=') {
                at = self.setting_value(at + 1)?;
            }
            match self.at(at)? {
                ']' => return Some(at + 1),
                ',' => at += 1,
                _ => return None,
            }
            let next = self.skip_comments(at);
            if self.text[next..].starts_with(']') {
                return Some(next + 1);
            }
        }
    }

    /// The end of the value at `at`, which a comma or a bracket follows.
    fn setting_value(&mut self, mut at: usize) -> Option<usize> {
        let start = at;
        let mut brackets = 0_usize;
        loop {
            at = match self.at(at)? {
                ',' | ']' => return (at > start).then_some(at),
                '}' => return None,
                '{' => self.group(at, GroupText::Any)?,
                '%' => self.comment(at)?,
                '\\' => self.after_escape(at),
                '[' if brackets == MAX_GROUP_DEPTH => return None,
                ch => {
                    brackets += usize::from(ch == '[');
                    at + ch.len_utf8()
                }
            };
        }
    }

    /// Remember that the arguments at `at` cannot be read as text.
    fn set_unread_at(&self, at: usize) {
        if let Some(SearchesFrom { searches, from }) = self.searches {
            searches.unread_at.set(Some(from + at));
        }
    }

    /// Whether they were already tried in vain as text.
    fn is_unread_at(&self, at: usize) -> bool {
        self.searches
            .is_some_and(|SearchesFrom { searches, from }| {
                searches.unread_at.get() == Some(from + at)
            })
    }

    /// The end of what a command with these parts takes from `at` on.
    fn signed(&mut self, parts: &[Part], mut at: usize) -> Option<usize> {
        // Whether the last thing read is options, after which any argument can be
        // on the next line.
        let mut after_option = false;
        for (index, part) in parts.iter().enumerate() {
            let near = if after_option {
                self.skip_comments(at)
            } else {
                at
            };
            let end = match *part {
                Part::Overlay => self.overlay(at),
                Part::Options => self.options(at, index == 0),
                Part::Option(holds) => self.option(self.skip_comments(at), holds),
                Part::ClosedOption => {
                    let next = self.skip_comments(at);
                    if self.text[next..].starts_with('[') {
                        self.option(next, GroupText::Any)
                    } else {
                        Some(at)
                    }
                }
                Part::RequiredOption => self.option(self.skip_comments(at), GroupText::Any),
                Part::SameLineOption(holds) => self.option(at, holds),
                Part::Group(holds) if holds.is_read() => self.group(self.skip_comments(at), holds),
                Part::Group(holds) => self.group(near, holds),
                Part::Token(holds) => {
                    let next = self.skip_to_token(at);
                    self.attempt(|reader| reader.group(next, holds))
                        .or_else(|| self.token(next))
                }
                Part::RawToken => {
                    let next = self.skip_comments(at);
                    match command(&self.text[next..]) {
                        _ if self.text[next..].starts_with('{') => {
                            Some(self.group(next, GroupText::Any)?)
                        }
                        Some((_, length)) => Some(next + length),
                        None => self.word(next).or_else(|| self.token(next)),
                    }
                }
                Part::Quantity => {
                    let next = self.skip_comments(at);
                    let start = skip_blank_lines(self.text, at);
                    if self.text[next..].starts_with('{') {
                        let end = self.attempt(|reader| reader.group(next, GroupText::Unit));
                        // With one of these in it, the group is the start of longer
                        // text.
                        match end {
                            Some(end) if self.text[next..end].contains(['#', '$', '%', '&']) => {
                                self.quantity(start)
                            }
                            _ => end,
                        }
                    } else {
                        self.quantity(start)
                    }
                }
                Part::Verbatim => match self.at(near) {
                    Some('{') => self.code_group(near),
                    _ => self.between_marks(near),
                },
                Part::Punctuation => self
                    .at(at)
                    .filter(|ch| matches!(ch, '.' | ';' | ':' | '!' | '?'))
                    .map(|_| at + 1),
                Part::Length => {
                    let next = self.skip_line_end(at);
                    number(&self.text[next..]).map(|length| next + length)
                }
                Part::Repeat => {
                    let mut last = at;
                    while let Some(end) =
                        self.attempt(|reader| reader.signed(&parts[..index], last))
                    {
                        last = end;
                    }
                    Some(last)
                }
                Part::AdjacentGroup => self.group(at, GroupText::Any),
                Part::Branch => self.group(self.skip_to_token(at), GroupText::Any),
                Part::Following => match self.at(at) {
                    Some(' ' | '\t') => Some(skip_spaces(self.text, at)),
                    Some('{') => self
                        .attempt(|reader| reader.group(at, GroupText::Any))
                        .or(Some(at)),
                    Some('}') | None => None,
                    Some('\n') => (self.skip_line_end(at) > at).then_some(at),
                    // These stay outside, where Pandoc takes them in or, before a
                    // line end, drops the whole command.
                    Some('\\' | '%' | '$') => Some(at),
                    Some(ch) => Some(at + ch.len_utf8()),
                },
                Part::Condition => self.condition(at),
                Part::Unreadable => None,
            };
            match end {
                Some(end) => {
                    after_option = !part.is_needed() && self.text[..end].ends_with(']');
                    at = end;
                }
                None if part.is_needed() => return None,
                None => {}
            }
        }
        Some(at)
    }

    /// The end of the first `\fi` from `at` on, whatever is before it.
    fn condition(&mut self, mut at: usize) -> Option<usize> {
        if let Some(SearchesFrom { searches, from }) = self.searches
            && searches
                .last_condition_end
                .is_none_or(|end| end < from + at)
        {
            return None;
        }
        loop {
            let length = self.text[at..].find(['\\', '%'])?;
            at = self.skip(at, length)?;
            if self.text[at..].starts_with('%') {
                at = self.comment(at)?;
                continue;
            }
            match command(&self.text[at..]) {
                // The blanks after its name belong to it.
                Some(("fi", length)) => return Some(skip_spaces(self.text, at + length)),
                Some((_, length)) => at += length,
                None => at = self.after_escape(at),
            }
        }
    }

    /// The end of all options and specifications of slides from `at` on. If they come
    /// first, a specification can be on the line after options.
    fn options(&mut self, at: usize, come_first: bool) -> Option<usize> {
        let mut last = None;
        loop {
            let from = last.unwrap_or(at);
            let next = self.skip_comments(from);
            let after_option = come_first && last.is_some() && self.text[..from].ends_with(']');
            let overlay = self.overlay(if after_option { next } else { from });
            match overlay.or_else(|| self.option(next, GroupText::Any)) {
                Some(end) => last = Some(end),
                None => return last,
            }
        }
    }

    /// The end of the comment that belongs to a block command with options or a star
    /// at its end, and of one more on the next line.
    fn trailing_comments(&mut self, end: usize) -> usize {
        if !self.text[..end].ends_with([']', '*']) {
            return end;
        }
        let first = self.skip_line_end(end);
        let line_end = |at: usize| {
            let rest = &self.text[at..];
            rest.starts_with('%')
                .then(|| at + rest.find('\n').unwrap_or(rest.len()))
        };
        match line_end(first) {
            Some(end) if end < self.text.len() => line_end(end + 1).unwrap_or(end),
            Some(end) => end,
            None => end,
        }
    }

    /// The end of the group after `\UseName` at `at`, and the name in it.
    fn used_name(&mut self, at: usize) -> Option<(&'a str, usize)> {
        let start = self.skip_to_token(at);
        let end = self.attempt(|reader| reader.group(start, GroupText::Any))?;
        Some((&self.text[start + 1..end - 1], end))
    }

    /// The command `name` whose name `\UseName` made and that ends at `at`, with its
    /// arguments, if complete. Blanks after it are not part of it.
    fn used_command(&mut self, name: &str, at: usize) -> Option<Invocation> {
        let is_block = is_listed(BLOCK_COMMANDS, name);
        if is_block && makes_block(name) {
            return None;
        }
        if needs_argument(name) && !is_block {
            let end = signatures(name)
                .iter()
                .find_map(|parts| self.attempt(|reader| reader.signed(parts, at)))?;
            return Some(Invocation {
                end,
                joins_next_line: false,
            });
        }
        let is_apart = self.text[at..].starts_with([' ', '\t']);
        if VERBATIM_COMMANDS.contains(&name) && is_apart {
            return None;
        }
        let next = skip_spaces(self.text, at);
        let takes_text = is_listed(FONT_SWITCHES, name) || is_listed(ACCENTS, name);
        if is_apart && !takes_text && self.text[next..].starts_with(['{', '<', '*']) {
            return Some(Invocation {
                end: at,
                joins_next_line: false,
            });
        }
        if !is_block && !PREFIXES.contains(&name) && name != "UseName" {
            let mut parsed = self.command(name, at)?;
            if parsed.end == at + 1 && self.text[at..].starts_with('*') {
                parsed.joins_next_line = true;
                parsed.end = skip_spaces(self.text, parsed.end);
            }
            return Some(parsed);
        }
        let (end, groups, has_options) = self.arguments(at);
        Some(Invocation {
            end,
            joins_next_line: groups == 0 && has_options,
        })
    }

    /// The end of the block that the command `name` is, which `\UseName` made and
    /// whose name ends at `at`. Only arguments that it needs can come after blanks.
    fn used_block(&mut self, name: &str, at: usize) -> Option<usize> {
        let next = skip_spaces(self.text, at);
        if next > at {
            let is_starred = self.text[next..].starts_with('*');
            if needs_argument(name) && is_starred {
                return None;
            }
            if !needs_argument(name) && (is_starred || self.text[next..].starts_with(['{', '<'])) {
                return Some(at);
            }
        }
        self.command(name, at).map(|parsed| parsed.end)
    }

    /// The end of the arguments of an unknown command from `at` on, how many groups
    /// there are and whether it has options. After the first group only more groups
    /// can follow, with no space before them.
    fn arguments(&mut self, mut at: usize) -> (usize, usize, bool) {
        let start = at;
        let mut groups = 0;
        let mut has_options = false;
        // Whether the last thing read is an overlay specification.
        let mut after_overlay = false;
        while groups == 0 {
            let next = skip_spaces(self.text, at);
            let bracket = self.skip_comments(at);
            // Only after options the argument can be on the next line.
            let group = match (after_overlay, has_options) {
                (true, _) => at,
                (false, true) => bracket,
                (false, false) => next,
            };
            if let Some(end) = self.attempt(|reader| reader.group(group, GroupText::Any)) {
                groups += 1;
                at = end;
            } else if !after_overlay && let Some(end) = self.overlay(next) {
                after_overlay = true;
                at = end;
            } else if let Some(end) =
                self.attempt(|reader| reader.balanced(bracket, '[', ']', GroupText::Any))
            {
                has_options = true;
                after_overlay = false;
                at = end;
            } else if at > start && !after_overlay {
                // Options without a group take the space after them.
                return (next, groups, has_options);
            } else {
                return (at, groups, has_options);
            }
        }
        while let Some(end) = self.attempt(|reader| reader.group(at, GroupText::Any)) {
            groups += 1;
            at = end;
        }
        (at, groups, has_options)
    }

    /// The end of the group after any options from `at` on.
    fn single_group(&mut self, at: usize, holds: GroupText) -> Option<usize> {
        let mut last = None;
        loop {
            let next = self.skip_comments(last.unwrap_or(at));
            match self.option(next, holds) {
                Some(end) => last = Some(end),
                None if last.is_some() => return self.group(next, GroupText::Any),
                None => return self.group(skip_spaces(self.text, at), GroupText::Any),
            }
        }
    }

    /// The arguments of the command `name`, which start at `at`, if complete.
    fn invocation(&mut self, name: &str, at: usize) -> Option<Invocation> {
        let org_signatures = match self.dialect {
            Dialect::Org => ORG_SIGNATURES,
            _ => &[],
        };
        let org_parts = org_signatures
            .iter()
            .find(|(_, names)| names.contains(&name))
            .map(|(parts, _)| *parts);
        let signatures = signatures(name);
        if org_parts.is_some() || !signatures.is_empty() {
            // The blanks after its name belong to a command.
            let start = skip_spaces(self.text, at);
            let end = org_parts
                .into_iter()
                .chain(signatures.iter().copied())
                .find_map(|parts| self.attempt(|reader| reader.signed(parts, start)));
            if end.is_none() && self.depth == 0 && self.dialect == Dialect::Markdown {
                self.set_unread_at(start);
            }
            let end = end?;
            return (self.skipped <= MAX_GROUP_DEPTH).then_some(Invocation {
                end,
                joins_next_line: false,
            });
        }
        // These take more groups too after a star or a specification of slides.
        let is_single = OPTIONAL_ARGUMENT.contains(&name)
            && !self.text[..at].ends_with('*')
            && (!EVALUATIONS.contains(&name)
                || self.dialect != Dialect::Org && is_evaluated(name, &self.text[at..]));
        let holds = match name {
            "input" => GroupText::Any,
            _ => GroupText::Formulas,
        };
        if is_single && let Some(end) = self.attempt(|reader| reader.single_group(at, holds)) {
            return Some(Invocation {
                end,
                joins_next_line: false,
            });
        }
        let (mut end, groups, has_options) = self.arguments(at);
        let mut joins_next_line = groups == 0 && has_options;
        let mut has_number = false;
        if groups == 0 && takes_number(name) {
            let next = self.skip_line_end(end);
            if let Some(length) = number(&self.text[next..]) {
                joins_next_line = false;
                has_number = true;
                end = next + length;
                while let Some(next) = self.attempt(|groups| groups.group(end, GroupText::Any)) {
                    end = next;
                }
            }
        }
        // An overlay specification or a number comes right before the argument.
        let is_adjacent = has_number || self.text[at..end].ends_with('>');
        let rest = &self.text[if groups == 0 && !is_adjacent {
            skip_spaces(self.text, end)
        } else {
            end
        }..];
        let unclosed = rest.starts_with('{');
        let is_complete = !unclosed && self.skipped <= MAX_GROUP_DEPTH;
        is_complete.then_some(Invocation {
            end,
            joins_next_line,
        })
    }

    /// The command `name` with its arguments, if complete. Its name ends at `at`.
    fn command(&mut self, name: &str, at: usize) -> Option<Invocation> {
        if name == "UseName"
            && self.dialect != Dialect::Org
            && let Some((used, end)) = self.used_name(at)
        {
            return self.used_command(used, end);
        }
        let starred = self.after_star(at);
        let end = if OPTION_COMMANDS.contains(&name) {
            let start = skip_spaces(self.text, starred);
            let end = self.options(start, true).unwrap_or(starred);
            self.trailing_comments(end)
        } else if name == "footnotemark" && !self.text[starred..].starts_with("{}") {
            let start = skip_spaces(self.text, starred);
            let overlay = self.overlay(start).unwrap_or(start);
            let end = if self.text[overlay..].starts_with('[') {
                self.option(overlay, GroupText::Any)?
            } else {
                overlay
            };
            if end > start { end } else { starred }
        } else if is_listed(SWITCHES, name) && is_listed(BLOCK_COMMANDS, name) {
            self.trailing_comments(starred)
        } else if is_listed(SWITCHES, name) || crate::latex::is_symbol(name) {
            let next = self.skip_line_end(starred);
            if self.text[starred..].starts_with("{}") {
                starred + 2
            } else if takes_number(name)
                && let Some(length) = number(&self.text[next..])
            {
                next + length
            } else {
                self.overlay(starred).unwrap_or(starred)
            }
        } else if is_listed(FONT_SWITCHES, name) {
            self.switched_text(at)?
        } else if is_listed(ACCENTS, name) {
            self.accent(starred)
        } else if VERBATIM_COMMANDS.contains(&name) {
            self.verbatim(name, at)?
        } else {
            return self.invocation(name, starred);
        };
        Some(Invocation {
            end,
            joins_next_line: false,
        })
    }

    /// The end of the group that a command opened, whose text begins at `at`.
    fn opened_group(&mut self, at: usize, holds: GroupText) -> Option<usize> {
        self.enter()?;
        let end = self.inlines(at, '}', holds)?;
        self.depth -= 1;
        Some(end)
    }

    /// The end of the letters and digits at `at`, if there are any.
    fn word(&self, at: usize) -> Option<usize> {
        let rest = &self.text[at..];
        let length = rest
            .find(|ch: char| !ch.is_alphanumeric())
            .unwrap_or(rest.len());
        (length > 0).then_some(at + length)
    }

    /// The end of what comes after the prefix `name`, which ends at `at`: a group, a
    /// formula, a command, a word or a character. A word after `\xspace` stays where
    /// it is, and a line end is left out.
    fn prefixed(&mut self, name: &str, at: usize) -> Option<usize> {
        let next = skip_spaces(self.text, at);
        match self.at(next)? {
            '\n' => (self.skip_line_end(at) > next).then_some(next),
            '}' => None,
            '%' => self.comment(next),
            '{' => self.group(next, GroupText::Prose),
            '$' => self.dollar_math(next),
            '\\' => self.token(next),
            ch if ch.is_alphanumeric() && name == "xspace" => Some(next),
            ch if ch.is_alphanumeric() => self.word(next),
            '-' => {
                let rest = &self.text[next..];
                let dashes = rest.len() - rest.trim_start_matches('-').len();
                Some(next + dashes.min(3))
            }
            ch => Some(next + ch.len_utf8()),
        }
    }

    /// Whether only blanks and a line end come between `at` and what a prefix takes.
    fn ends_name(&self, at: usize, end: usize) -> bool {
        self.text[end..].starts_with('\n') && skip_spaces(self.text, at) == end
    }

    /// The end of the braces of a command that stands for its value, if they are
    /// empty: the command vanishes then. Code after it stays code.
    fn empty_value(&self, name: &str, at: usize) -> Option<usize> {
        let next = skip_spaces(self.text, at);
        let is_empty = self.dialect != Dialect::Org
            && EVALUATIONS.contains(&name)
            && self.text[next..].starts_with("{}")
            && !self.text[next + 2..].starts_with('`');
        is_empty.then_some(next + 2)
    }

    /// The command at `at` that can be used inside a paragraph.
    fn inline_invocation(&mut self, at: usize) -> Option<Invocation> {
        let text = &self.text[at..];
        if is_math_environment(text) {
            return Some(Invocation {
                end: at + environment(text)?,
                joins_next_line: false,
            });
        }
        let (name, length) = command(text)?;
        if matches!(name, "begin" | "end")
            || needs_definition(name)
            || is_listed(BLOCK_COMMANDS, name)
        {
            return None;
        }
        if PREFIXES.contains(&name) && self.dialect != Dialect::Org {
            let end = self.attempt(|reader| reader.prefixed(name, at + length))?;
            return Some(Invocation {
                end,
                joins_next_line: self.ends_name(at + length, end),
            });
        }
        if let Some(value_end) = self.empty_value(name, at + length) {
            let next = self.at(value_end)?;
            if matches!(next, ' ' | '\t') {
                return Some(Invocation {
                    end: skip_spaces(self.text, value_end),
                    joins_next_line: false,
                });
            }
            let end = self.attempt(|reader| reader.prefixed(name, value_end))?;
            return Some(Invocation {
                end,
                joins_next_line: self.ends_name(value_end, end),
            });
        }
        // Without an end this is a command like any unknown one.
        if OPENING_COMMANDS.contains(&name)
            && let Some(end) =
                self.attempt(|reader| reader.opened_group(at + length, GroupText::Prose))
        {
            return Some(Invocation {
                end,
                joins_next_line: false,
            });
        }
        let mut parsed = self.command(name, at + length)?;
        // Without arguments, blanks after a control word belong to it.
        let starred = self.after_star(at + length);
        if parsed.end == starred {
            parsed.joins_next_line = starred > at + length;
            parsed.end = skip_spaces(self.text, parsed.end);
        }
        Some(parsed)
    }
}

/// Name of the control sequence at the start of `text`, and its length.
pub(super) fn command(text: &str) -> Option<(&str, usize)> {
    let rest = text.strip_prefix('\\')?;
    let bytes = rest.as_bytes();
    let mut length = 0;
    while bytes.get(length).is_some_and(u8::is_ascii_alphabetic) {
        length += 1;
    }
    if bytes.get(length).is_some_and(|byte| !byte.is_ascii()) {
        length = rest
            .find(|ch: char| !ch.is_alphabetic())
            .unwrap_or(rest.len());
    }
    (length > 0).then(|| (&rest[..length], 1 + length))
}

/// How an environment ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum EnvironmentEnd {
    /// At the `\end` that `environment` finds.
    Balanced,
    /// Too few follow for the environments of this name inside it. Then it ends
    /// after the first one, which is before this place.
    First(usize),
    Missing,
}

/// Where environments begin, and how each of them ends.
pub(super) fn environments(text: &str) -> HashMap<usize, EnvironmentEnd> {
    let mut found = HashMap::new();
    let mut open: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut ends: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut at = 0;
    while let Some(offset) = text[at..].find('\\') {
        at += offset;
        let rest = &text[at..];
        let name = |mark: &str| {
            let argument = rest.strip_prefix(mark)?;
            group(argument, '{', '}').map(|length| &argument[..length])
        };
        if let Some(name) = name("\\begin") {
            open.entry(name).or_default().push(at);
        } else if let Some(name) = name("\\end") {
            let end = at + "\\end".len() + name.len();
            ends.entry(name).or_default().push(end);
            if let Some(begin) = open.get_mut(name).and_then(Vec::pop) {
                found.insert(begin, EnvironmentEnd::Balanced);
            }
        }
        at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
    }
    for (name, begins) in open {
        let ends = ends.get(name).map_or(&[][..], Vec::as_slice);
        for begin in begins {
            let first = ends.get(ends.partition_point(|end| *end <= begin));
            found.insert(
                begin,
                first.map_or(EnvironmentEnd::Missing, |end| EnvironmentEnd::First(*end)),
            );
        }
    }
    found
}

/// `\begin{name}...\end{name}` with nested environments of the same name.
pub(super) fn environment(text: &str) -> Option<usize> {
    let name_length = group(text.strip_prefix("\\begin")?, '{', '}')?;
    let name = &text["\\begin".len()..][..name_length];
    let (open, close) = (format!("\\begin{name}"), format!("\\end{name}"));
    let mut depth = 1usize;
    let mut at = open.len();
    loop {
        at += text[at..].find('\\')?;
        if text[at..].starts_with(&close) {
            at += close.len();
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        } else if text[at..].starts_with(&open) {
            at += open.len();
            depth += 1;
        } else {
            at += 1 + text[at + 1..].chars().next().map_or(0, char::len_utf8);
        }
    }
}

/// Display-math environments are part of the paragraph around them.
pub(super) fn is_math_environment(text: &str) -> bool {
    text.strip_prefix("\\begin{")
        .and_then(|rest| rest.split_once('}'))
        .is_some_and(|(name, _)| {
            matches!(
                name.trim_end_matches('*'),
                "align"
                    | "alignat"
                    | "displaymath"
                    | "eqnarray"
                    | "equation"
                    | "flalign"
                    | "gather"
                    | "math"
                    | "multline"
            )
        })
}

struct Invocation {
    end: usize,
    /// It ends in options or a star, which take in the line end after them.
    joins_next_line: bool,
}

/// The end of a command that a paragraph of Markdown can hold, with its arguments.
pub(super) fn inline_command(text: &str) -> Option<usize> {
    let parsed = Groups::new(text).inline_invocation(0);
    parsed.map(|parsed| parsed.end)
}

/// The name of the toggle that the `\iftoggle` at the start of `text` asks for, and
/// the end of its three groups.
pub(super) fn toggle(text: &str) -> Option<(&str, usize)> {
    let (_, length) = command(text).filter(|(name, _)| *name == "iftoggle")?;
    let mut groups = Groups::new(text);
    let start = skip_spaces(text, groups.after_star(length));
    let start = groups.overlay(start).unwrap_or(start);
    let end = groups.signed(LAST_TOGGLE, start)?;
    let name_end = groups.group(start, GroupText::Any)?;
    Some((&text[start + 1..name_end - 1], end))
}

/// The end of a command that a paragraph of Textile can hold.
pub(super) fn textile_inline_command(text: &str, searches: SearchesFrom<'_>) -> Option<usize> {
    let mut groups = Groups {
        dialect: Dialect::Textile,
        ..Groups::within(text, Some(searches))
    };
    groups.inline_invocation(0).map(|parsed| parsed.end)
}

/// The same for Org. The command can end in white space.
pub(super) fn org_inline_command(text: &str, searches: SearchesFrom<'_>) -> Option<usize> {
    let mut groups = Groups {
        dialect: Dialect::Org,
        ..Groups::within(text, Some(searches))
    };
    groups.inline_invocation(0).map(|parsed| parsed.end)
}

/// Return the raw span and consumed length. After options or a star, a single newline
/// joins the command to the next line. Keep it in the raw span if indentation
/// follows it.
pub(super) fn markdown_inline_command(
    text: &str,
    searches: SearchesFrom<'_>,
) -> Option<(usize, usize)> {
    let parsed = Groups::within(text, Some(searches)).inline_invocation(0)?;
    if parsed.joins_next_line
        && let Some(next) = option_continuation(text, parsed.end)
    {
        let name = command(text).map_or("", |(name, _)| name);
        if PREFIXES.contains(&name) || EVALUATIONS.contains(&name) {
            // The blanks before the line end vanish with it.
            let raw_end = text[..parsed.end].trim_end_matches([' ', '\t']).len();
            return Some((raw_end, parsed.end + 1));
        }
        let raw_end = if next == parsed.end + 1 {
            parsed.end
        } else {
            next
        };
        return Some((raw_end, next));
    }
    Some((parsed.end, parsed.end))
}

fn option_continuation(text: &str, end: usize) -> Option<usize> {
    text[end..].strip_prefix('\n')?;
    let next = skip_spaces(text, end + 1);
    (!text[next..].is_empty() && !text[next..].starts_with('\n')).then_some(next)
}

/// Whether a command is a block whatever follows it, also if `\UseName` makes it.
/// A definition is only found by its own name.
fn makes_block(name: &str) -> bool {
    (is_listed(BLOCK_COMMANDS, name) || is_listed(LEADING_COMMANDS, name)) && !is_definition(name)
}

/// One environment or stand-alone command.
pub(super) fn block_within(text: &str, searches: Option<SearchesFrom<'_>>) -> Option<usize> {
    if is_math_environment(text) {
        return None;
    }
    let from = |next: usize| {
        searches.map(|searches| SearchesFrom {
            from: searches.from + next,
            ..searches
        })
    };
    if let Some(length) = environment(text) {
        return Some(length);
    }
    let (mut name, mut length) = command(text)?;
    let used = if name == "UseName" {
        Groups::within(text, searches).used_name(length)
    } else {
        None
    };
    let is_made = used.is_some_and(|(used, _)| makes_block(used));
    if let Some((used, end)) = used {
        if is_made {
            (name, length) = (used, end);
        } else if is_listed(INLINE_COMMANDS, used) || needs_argument(used) {
            return None;
        }
    }
    if matches!(name, "begin" | "end")
        || is_listed(INLINE_COMMANDS, name)
        || is_listed(ACCENTS, name)
        || crate::latex::is_symbol(name)
    {
        return None;
    }
    if PREFIXES.contains(&name) {
        // Only a command after it can form a block.
        let next = skip_spaces(text, length);
        let is_repeated = command(&text[next..]).is_none_or(|(name, _)| PREFIXES.contains(&name));
        return (!is_repeated)
            .then(|| block_within(&text[next..], from(next)))
            .flatten()
            .map(|length| next + length);
    }
    if let Some(length) = definition_length(text) {
        return Some(length);
    }
    if needs_definition(name) {
        return None;
    }
    if let Some(parts) = block_form(name) {
        let read = |parts: &[Part]| {
            let mut groups = Groups::within(text, searches);
            let start = skip_spaces(text, groups.after_star(length));
            groups.signed(parts, start)
        };
        // In a paragraph such a command is read as text first.
        let groups = Groups::within(text, searches);
        let start = skip_spaces(text, groups.after_star(length));
        let is_text = !is_listed(LEADING_COMMANDS, name)
            && !groups.is_unread_at(start)
            && signatures(name).iter().any(|parts| read(parts).is_some());
        return if is_text { None } else { read(parts) };
    }
    if !is_listed(BLOCK_COMMANDS, name)
        && !is_listed(LEADING_COMMANDS, name)
        && needs_argument(name)
    {
        return None;
    }
    let mut at = length;
    if matches!(name, "setlength" | "addtolength")
        && let Some((_, target)) = command(&text[at..])
    {
        at += target;
    }
    let mut groups = Groups::within(text, searches);
    let end = if is_made {
        groups.used_block(name, at)
    } else {
        groups.command(name, at).map(|parsed| parsed.end)
    };
    let end = match end {
        Some(end) => end,
        None if name == "iftoggle" => groups.last_toggle(at)?,
        None => return None,
    };
    if is_evaluated(name, &text[at..]) {
        return None;
    }
    // The blanks after this one are in the raw TeX of a paragraph only.
    let end = if name == "iftoggle" {
        text[..end].trim_end_matches([' ', '\t']).len()
    } else {
        end
    };
    // A label belongs to the heading or caption it follows.
    let tail = Groups::new(text).skip_line_end(end);
    let end = match command(&text[tail..]) {
        Some(("label", length)) if LABELED_COMMANDS.contains(&name) => {
            let label = Groups::within(text, searches).command("label", tail + length);
            label
                .map(|parsed| parsed.end)
                .filter(|label| text[..*label].ends_with('}'))
                .unwrap_or(end)
        }
        _ => end,
    };
    if is_listed(BLOCK_COMMANDS, name) || is_listed(LEADING_COMMANDS, name) {
        return Some(end);
    }
    // Any other command has to end its line or lead to one of those.
    let next = skip_spaces(text, end);
    let rest = &text[next..];
    if rest.is_empty() || rest.starts_with('\n') {
        return Some(end);
    }
    let (following, _) = command(rest)?;
    let is_block = is_listed(BLOCK_COMMANDS, following) && following != "documentclass"
        || is_listed(LEADING_COMMANDS, following)
        || is_definition(following) && !matches!(following, "global" | "let");
    // Look at the next command only then: there can be any number of others.
    is_block
        .then(|| block_within(rest, from(next)))
        .flatten()
        .map(|length| next + length)
}

/// Whether the rest of the document belongs to the command at the start of `text`.
pub(super) fn starts_document(text: &str) -> bool {
    command(text).is_some_and(|(name, _)| name == "documentclass")
}

/// Whether all text after the start of `text` is unread TeX.
pub(super) fn ends_input(text: &str) -> bool {
    command(text).is_some_and(|(name, _)| name == "endinput")
}

/// Whether the body of a document begins at the start of `text`.
pub(super) fn begins_document(text: &str) -> bool {
    text.strip_prefix("\\begin")
        .is_some_and(|name| name[skip_spaces(name, 0)..].starts_with("{document}"))
}

/// The place after the brace at `at`, or after the backslash there and the
/// character that it escapes.
pub(super) fn after_mark(text: &str, at: usize) -> usize {
    if text[at..].starts_with('\\') {
        Groups::new(text).after_escape(at)
    } else {
        at + 1
    }
}

/// The last opening brace in `text` that no other closes.
pub(super) fn last_open_brace(text: &str) -> Option<usize> {
    let mut open = Vec::new();
    let mut at = 0;
    while let Some(offset) = text[at..].find(['\\', '%', '{', '}']) {
        at += offset;
        match text.as_bytes()[at] {
            b'\\' => at += text[at + 1..].chars().next().map_or(0, char::len_utf8),
            b'%' => at += text[at..].find('\n').unwrap_or(text.len() - at - 1),
            b'{' => open.push(at),
            _ => {
                open.pop();
            }
        }
        at += 1;
    }
    open.pop()
}

/// Where a raw TeX block can start after one that ends at `end`.
pub(super) fn after_block(text: &str, end: usize) -> usize {
    let next = skip_spaces(text, end);
    if text[next..].starts_with('\n') {
        skip_spaces(text, next + 1)
    } else {
        next
    }
}

pub(super) fn markdown_block(text: &str, searches: SearchesFrom<'_>) -> Option<usize> {
    let end = block_within(text, Some(searches))?;
    if option_continuation(text, end).is_some()
        && command(text).is_some_and(|(name, _)| !is_listed(LEADING_COMMANDS, name))
        && Groups::within(text, Some(searches))
            .inline_invocation(0)
            .is_some_and(|parsed| parsed.joins_next_line && parsed.end == end)
    {
        return None;
    }
    Some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searched_lists_are_sorted() {
        for names in [
            BLOCK_COMMANDS,
            LEADING_COMMANDS,
            INLINE_COMMANDS,
            SWITCHES,
            FONT_SWITCHES,
            ACCENTS,
        ] {
            assert!(names.is_sorted(), "{names:?}");
        }
    }

    #[test]
    fn open_groups_take_linear_time() {
        for unit in [
            "\\foo{",
            "\\foo{a\n\n",
            "a \\foo{b\n\n",
            "\\foo[",
            "\\foo[a ",
            "\\url{%",
            "\\cites[a]{b}",
            "\\enquote[a ",
            "\\SIrange{",
            "\\SI{a}{",
            "\\lstinline{",
            "\\lstinline[a=[",
            "\\inteval{",
            "\\inteval{}",
            "\\UseName{",
            "\\UseName{x}",
            "\\UseName{it}",
            "\\UseName{UseName}",
            "\\UseName %a\n",
            "\\newenvironment\n",
            "\\newtheorem{x}{",
            "\\item[a]%b\n",
            "\\footnotemark[",
            "\\xspace",
            "\\ifdim ",
            "\\emph%a\n",
            "# a \\foo{b\n\n",
            "# a \\begin{b}\n",
            "a \\begin{equation} ",
            "\\textbf{\\(x ",
            "\\textbf{$$x ",
            "\\textbf{% ",
            "\\textbf{\\foo[",
            "%\\foo{\n",
            "\\footnote{\\begin{q}} ",
            "\\foo[{x ",
            "\\emph\\emph",
            "\\emph\\begin{equation} ",
            "\\emph\\begin{equation} {",
            "\\emph\\begin{equation} {\\end{equation} ",
            "\\footnote{\\begin{q} {\\end{q} ",
            "\\emph\\begin{equation}{\\end{equation}} ",
            "\\it\\begin{equation} ",
            "\\title\\begin{equation}{\\end{equation}}\n\n",
            "\\emph\\end{",
            "\\si x {",
            "\\si x \\foo[",
            "\\si $",
            "\\foo<1",
            "\\foo %a\n",
            "\\emph\\\\[",
            "\\it {",
            "\\it \\foo[",
            "\\it $x",
            "\\it } ",
            "\\emph\n\n",
            "[\\foo{",
            "[![a](\\it.png) ",
            "| \\foo{ |\n\n",
        ] {
            let limit = std::time::Duration::from_secs(10);
            crate::linear_time::assert_linear(unit, 20_000, limit, |size| {
                let source = format!("{}}}] \\end{{b}}\n", unit.repeat(size));
                assert!(crate::md::parser::parse(&source, &Default::default()).is_ok());
            });
        }
        // An environment does not end where it begins.
        let ends = environments(r"\end{q}\begin{q}\begin{q}\end{q}");
        assert_eq!(ends[&7], EnvironmentEnd::First(32));
        assert_eq!(ends[&16], EnvironmentEnd::Balanced);
        assert_eq!(
            environments(r"\end{q}\begin{q}")[&7],
            EnvironmentEnd::Missing
        );
        assert_eq!(group("{a\n\nb}c", '{', '}'), None);
        assert_eq!(inline_command("\\foo{a\n\nb}c"), Some(10));
        assert_eq!(inline_command("\\textbf{a\n\nb}c"), None);
        assert_eq!(inline_command("\\iftoggle{x} {y}\n\n{z}. b"), Some(22));
        assert_eq!(inline_command("\\iftoggle{x}{y} b"), None);
        let nested = |depth: usize| format!("{}{}", "{".repeat(depth), "}".repeat(depth));
        assert_eq!(group(&nested(256), '{', '}'), Some(512));
        assert_eq!(group(&nested(257), '{', '}'), None);
    }
}
