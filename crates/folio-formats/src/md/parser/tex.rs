//! Raw TeX recognition and expansion of macros defined in the document.
use std::collections::HashMap;

/// Total macro replacements allowed for one expansion.
const MAX_REPLACEMENTS: usize = 2000;
const MAX_EXPANDED_BYTES: usize = 1024 * 1024;

/// Commands that end a paragraph wherever they appear.
const BLOCK_COMMANDS: &[&str] = &[
    "addcontentsline",
    "addtocounter",
    "address",
    "author",
    "bibliography",
    "bibliographystyle",
    "caption",
    "chapter",
    "closing",
    "date",
    "documentclass",
    "hrule",
    "include",
    "item",
    "listoffigures",
    "listoftables",
    "maketitle",
    "markboth",
    "markright",
    "newcommand",
    "newenvironment",
    "newtheorem",
    "opening",
    "par",
    "paragraph",
    "parbox",
    "part",
    "providecommand",
    "raggedright",
    "renewcommand",
    "renewenvironment",
    "section",
    "signature",
    "strut",
    "subfile",
    "subparagraph",
    "subsection",
    "subsubsection",
    "subtitle",
    "title",
    "usepackage",
];

/// Commands that form a block even when text follows on the same line.
const LEADING_COMMANDS: &[&str] = &[
    "clearpage",
    "hspace",
    "input",
    "newpage",
    "pagebreak",
    "vspace",
];

/// Commands that never form a block on their own.
const INLINE_COMMANDS: &[&str] = &[
    "Cref",
    "LaTeX",
    "P",
    "S",
    "TeX",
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
    "it",
    "itshape",
    "j",
    "l",
    "label",
    "ldots",
    "mbox",
    "newline",
    "noindent",
    "o",
    "oe",
    "pounds",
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
    "vref",
];

/// Commands that need this many arguments; they are inline unless listed above.
const REQUIRED_ARGUMENTS: &[(&str, usize)] = &[
    ("DeclareMathOperator", 2),
    ("ac", 1),
    ("acs", 1),
    ("addtocounter", 2),
    ("author", 1),
    ("autocite", 1),
    ("bibliography", 1),
    ("blockquote", 1),
    ("caption", 1),
    ("chapter", 1),
    ("cite", 1),
    ("citealp", 1),
    ("citealt", 1),
    ("citeauthor", 1),
    ("citep", 1),
    ("cites", 1),
    ("citet", 1),
    ("citeyear", 1),
    ("citeyearpar", 1),
    ("colorbox", 2),
    ("date", 1),
    ("documentclass", 1),
    ("emph", 1),
    ("enquote", 1),
    ("ensuremath", 1),
    ("footcite", 1),
    ("footcitetext", 1),
    ("footnote", 1),
    ("footnotetext", 1),
    ("gls", 1),
    ("hl", 1),
    ("href", 2),
    ("hyperlink", 2),
    ("hyperref", 1),
    ("hypertarget", 2),
    ("includegraphics", 1),
    ("newenvironment", 3),
    ("newtheorem", 1),
    ("nocite", 1),
    ("num", 1),
    ("paragraph", 1),
    ("parbox", 2),
    ("parencite", 1),
    ("parencites", 1),
    ("part", 1),
    ("renewenvironment", 3),
    ("section", 1),
    ("si", 1),
    ("smartcite", 1),
    ("SI", 2),
    ("Cite", 1),
    ("Textcite", 1),
    ("sout", 1),
    ("st", 1),
    ("subparagraph", 1),
    ("subsection", 1),
    ("subsubsection", 1),
    ("subtitle", 1),
    ("supercite", 1),
    ("textbf", 1),
    ("textcite", 1),
    ("textcolor", 2),
    ("textit", 1),
    ("textrm", 1),
    ("textsc", 1),
    ("textsf", 1),
    ("textsubscript", 1),
    ("textsuperscript", 1),
    ("texttt", 1),
    ("thanks", 1),
    ("title", 1),
    ("underline", 1),
    ("url", 1),
];

/// Commands whose argument is a list of citation keys.
const CITATION_COMMANDS: &[&str] = &[
    "Cite",
    "Textcite",
    "autocite",
    "cite",
    "citealp",
    "citealt",
    "citeauthor",
    "citep",
    "cites",
    "citet",
    "citeyear",
    "citeyearpar",
    "footcite",
    "footcitetext",
    "nocite",
    "parencite",
    "parencites",
    "smartcite",
    "supercite",
    "textcite",
];

/// Commands whose last argument is text without a blank line or a block.
const PROSE_COMMANDS: &[&str] = &[
    "MakeUppercase",
    "SI",
    "address",
    "caption",
    "chapter",
    "closing",
    "date",
    "emph",
    "enquote",
    "hl",
    "href",
    "hyperlink",
    "hyperref",
    "lowercase",
    "opening",
    "paragraph",
    "part",
    "section",
    "si",
    "signature",
    "sout",
    "st",
    "subparagraph",
    "subsection",
    "subsubsection",
    "subtitle",
    "textbf",
    "textgreek",
    "textit",
    "textmd",
    "textnormal",
    "textrm",
    "textsc",
    "textsf",
    "textsl",
    "textsubscript",
    "textsuperscript",
    "texttt",
    "textup",
    "uline",
    "underline",
    "uppercase",
];

/// Commands whose last argument is text that can hold paragraphs and blocks.
const PARAGRAPH_COMMANDS: &[&str] = &[
    "author",
    "blockquote",
    "colorbox",
    "footnote",
    "footnotetext",
    "hypertarget",
    "parbox",
    "textcolor",
    "thanks",
    "title",
];

/// Commands whose arguments are not read, but cannot hold a blank line.
const LINE_COMMANDS: &[&str] = &["addtocounter", "documentclass", "newtheorem"];

/// Commands that switch the font for the text after them, which belongs to them.
const FONT_SWITCHES: &[&str] = &[
    "bf", "bfseries", "em", "it", "itshape", "rm", "scshape", "sl", "slshape", "tt", "ttfamily",
];

/// Commands that set an accent on the character after them, if there is one.
const ACCENTS: &[&str] = &["H", "b", "c", "d", "k", "r", "t", "u", "v"];

/// Commands that stay text unless braces follow, though others like them take a
/// single character too.
const BRACED_COMMANDS: &[&str] = &[
    "chapter",
    "paragraph",
    "part",
    "section",
    "signature",
    "subparagraph",
    "subsection",
    "subsubsection",
];

/// Commands that take everything up to the next use of the character after them.
const VERBATIM_COMMANDS: &[&str] = &["Verb", "lstinline", "verb"];

/// Font-size and fill switches take no argument, so a group after one is text.
const SWITCHES: &[&str] = &[
    "BooleanFalse",
    "BooleanTrue",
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

fn required_arguments(name: &str) -> usize {
    REQUIRED_ARGUMENTS
        .iter()
        .find(|(command, _)| *command == name)
        .map_or_else(
            || usize::from(PROSE_COMMANDS.contains(&name)),
            |(_, count)| *count,
        )
}

/// Whether the last argument of a command can be a single character or command.
fn takes_token(name: &str) -> bool {
    name == "textcolor" || (PROSE_COMMANDS.contains(&name) && !BRACED_COMMANDS.contains(&name))
}

/// Whether empty lines can come before the last argument of a command.
fn crosses_blank_lines(name: &str) -> bool {
    takes_token(name) || matches!(name, "colorbox" | "hypertarget")
}

/// Whether a number or a length can be the first argument of a command. It cannot
/// if the command needs an argument or stands for a character of text.
fn takes_number(name: &str) -> bool {
    required_arguments(name) == 0
        && !SWITCHES.contains(&name)
        && !(INLINE_COMMANDS.contains(&name) && crate::latex::is_symbol(name))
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
        // Without digits after it, a full stop ends the sentence.
        None if fraction == point => whole,
        None => fraction,
    };
    (!text[end..].starts_with(char::is_alphanumeric)).then_some(end)
}

/// The place after spaces and line ends, also if they make empty lines.
fn skip_blank_lines(text: &str, at: usize) -> usize {
    at + (text[at..].len() - text[at..].trim_start_matches([' ', '\t', '\n']).len())
}

/// How many groups can follow a command with spaces between them.
fn expected_arguments(name: &str) -> usize {
    match name {
        "newcommand" | "renewcommand" | "providecommand" => 2,
        _ => required_arguments(name),
    }
}

#[derive(Clone, Debug)]
pub(super) struct Macro {
    arguments: usize,
    default: Option<String>,
    body: String,
}

pub(super) type Macros = HashMap<String, Macro>;

fn skip_spaces(text: &str, at: usize) -> usize {
    at + (text[at..].len() - text[at..].trim_start_matches([' ', '\t']).len())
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
fn group(text: &str, open: char, close: char) -> Option<usize> {
    balanced(text, open, close, GroupText::Lines)
}

/// What the text of a group can hold.
#[derive(Clone, Copy, Eq, PartialEq)]
enum GroupText {
    /// Anything: Pandoc does not read the argument of an unknown command.
    Any,
    /// Anything but a blank line.
    Lines,
    /// Citation keys with commas between them.
    Keys,
    /// Text that Pandoc reads as inlines: no blank line and no block.
    Prose,
    /// Text that Pandoc reads as blocks.
    Paragraphs,
}

impl GroupText {
    /// What the last argument of a command holds.
    fn of(name: &str) -> Self {
        if CITATION_COMMANDS.contains(&name) {
            Self::Keys
        } else if PROSE_COMMANDS.contains(&name) {
            Self::Prose
        } else if PARAGRAPH_COMMANDS.contains(&name) {
            Self::Paragraphs
        } else if LINE_COMMANDS.contains(&name) {
            Self::Lines
        } else {
            Self::Any
        }
    }

    fn is_read(self) -> bool {
        matches!(self, Self::Keys | Self::Prose | Self::Paragraphs)
    }
}

fn balanced(text: &str, open: char, close: char, holds: GroupText) -> Option<usize> {
    Groups::new(text).balanced(0, open, close, holds)
}

/// Finds where groups end, in one pass. Positions are offsets in `text`.
struct Groups<'a> {
    text: &'a str,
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
    fn new(text: &'a str) -> Self {
        Self {
            text,
            depth: 0,
            commands: 0,
            skipped: 0,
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
            GroupText::Any | GroupText::Lines => self.balanced(at, '{', '}', holds),
            GroupText::Keys => self.keys(at + 1),
            GroupText::Prose | GroupText::Paragraphs => {
                self.enter()?;
                let end = self.inlines(at + 1, holds)?;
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
                '%' => {
                    at = self.comment(at)?;
                    blank = false;
                    continue;
                }
                '\n' if blank && holds != GroupText::Any => return None,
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

    /// The place after the brace that ends the text from `at` on.
    fn inlines(&mut self, mut at: usize, holds: GroupText) -> Option<usize> {
        let mut blank = false;
        while let Some(ch) = self.at(at) {
            at = match ch {
                '}' => return Some(at + 1),
                '{' => self.group(at, holds)?,
                '%' => self.comment(at)?,
                '$' => self.dollar_math(at)?,
                '\\' => self.control(at, holds)?,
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
        let around = self.depth;
        let mut open = 1usize;
        // Where it ends if too few ends follow for those inside it.
        let mut first = None;
        let mut at = name_end;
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
                        return None;
                    }
                    if open == 0 {
                        return Some(end);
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
                    self.enter()?;
                    at + 1
                }
                '}' if self.depth == around => return first,
                '}' => {
                    self.depth -= 1;
                    at + 1
                }
                _ => at + ch.len_utf8(),
            };
        }
        first.filter(|_| self.depth == around)
    }

    /// The end of the text between two of the same character on one line, which
    /// follows the name of a command.
    fn verbatim(&mut self, name: &str, at: usize) -> Option<usize> {
        let at = at + usize::from(self.text[at..].starts_with('*'));
        let mut start = skip_spaces(self.text, at);
        if name == "lstinline" {
            if self.text[start..].starts_with('[') {
                start = self.balanced(start, '[', ']', GroupText::Lines)?;
            }
            if self.text[start..].starts_with('{') {
                return self.group(start, GroupText::Any);
            }
        }
        let mark = self
            .at(start)
            .filter(|ch| !matches!(ch, '\n' | '%' | '\\'))?;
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
            "def" => return macro_definition(name, &rest[length..]).map(|(.., used)| end + used),
            "newcommand" | "renewcommand" | "providecommand" => {
                return new_command(&rest[length..]).map(|(.., used)| end + used);
            }
            "let" => {
                let (_, target) = command(&rest[length..])?;
                let value = skip_spaces(self.text, end + target);
                let value = value + usize::from(self.text[value..].starts_with('='));
                return match self.at(value)? {
                    '$' | '}' => None,
                    _ => Some(value),
                };
            }
            // Outside a group, a label needs its argument.
            "label" => return Some(self.optional_group(end)),
            _ => {}
        }
        if VERBATIM_COMMANDS.contains(&name) {
            return self.verbatim(name, end);
        }
        if holds == GroupText::Prose && BLOCK_COMMANDS.contains(&name) {
            return None;
        }
        if SWITCHES.contains(&name)
            || FONT_SWITCHES.contains(&name)
            || ACCENTS.contains(&name)
            || crate::latex::is_symbol(name)
        {
            return Some(end);
        }
        let argument = GroupText::of(name);
        if argument.is_read() && argument != GroupText::Keys && expected_arguments(name) <= 1 {
            // In text a single character can be the argument, and options are read
            // like the text around them.
            let next = end + self.text[end..].find(|ch: char| !super::scan::is_space(ch))?;
            return match self.at(next)? {
                '}' => None,
                '{' => self.group(next, argument),
                _ => Some(next),
            };
        }
        self.invocation(name, self.after_star(end))
            .map(|parsed| parsed.end)
    }

    /// The place after the star of the command whose name ends at `at`, if it has
    /// one. Spaces can come before it.
    fn after_star(&self, at: usize) -> usize {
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
        let next = skip_blank_lines(self.text, end);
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
                '\\' => self.attempt(|groups| groups.control(at, GroupText::Prose)),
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
                    Some((
                        "begin" | "end" | "def" | "let" | "newcommand" | "renewcommand"
                        | "providecommand",
                        _,
                    ))
                    | None => groups.control(at, GroupText::Prose),
                    Some(_) => groups.inline_invocation(at).map(|parsed| parsed.end),
                });
                self.commands -= 1;
                end
            }
            '\n' | '#' | '$' | '%' | '&' | '^' | '_' | '{' | '}' | '~' => None,
            ch => Some(at + ch.len_utf8()),
        }
    }

    /// The end of the arguments from `at` on. Once a command has the `expected`
    /// groups, only more groups can follow, with no space before them. A command
    /// whose argument is read takes no more than it expects.
    fn arguments(
        &mut self,
        name: &str,
        mut at: usize,
        last: GroupText,
        takes_more: bool,
    ) -> (usize, usize, bool) {
        let start = at;
        let expected = expected_arguments(name);
        let mut groups = 0;
        let mut has_options = false;
        let options = match last {
            GroupText::Any => GroupText::Any,
            _ => GroupText::Lines,
        };
        loop {
            let is_open = groups < expected.max(1);
            if !is_open && !takes_more {
                return (at, groups, has_options);
            }
            let next = match (is_open, last.is_read()) {
                (false, _) => at,
                (true, false) => skip_spaces(self.text, at),
                (true, true) if groups + 1 == expected && crosses_blank_lines(name) => {
                    skip_blank_lines(self.text, at)
                }
                (true, true) => self.skip_line_end(at),
            };
            let holds = if last.is_read() && groups + 1 < expected {
                GroupText::Any
            } else {
                last
            };
            if let Some(end) = self.attempt(|reader| reader.group(next, holds)) {
                groups += 1;
                at = end;
            } else if groups + 1 == expected
                && takes_token(name)
                && (name != "hyperref" || has_options)
                && let Some(end) = self.token(next)
            {
                groups += 1;
                at = end;
            } else if is_open
                && let Some(end) = self.attempt(|reader| reader.balanced(next, '[', ']', options))
            {
                has_options = true;
                at = end;
            } else if groups == 0 && at > start {
                // Options without a group take the space after them.
                return (next, groups, has_options);
            } else {
                return (at, groups, has_options);
            }
        }
    }

    /// The arguments of the command `name`, which start at `at`, if complete.
    fn invocation(&mut self, name: &str, at: usize) -> Option<Invocation> {
        let holds = GroupText::of(name);
        let takes_more = !holds.is_read() || matches!(name, "cites" | "parencites");
        let (mut end, groups, has_options) = self.arguments(name, at, holds, takes_more);
        let mut joins_next_line = groups == 0 && has_options;
        let mut has_number = false;
        if groups == 0 && takes_number(name) {
            let next = self.skip_line_end(end);
            if let Some(length) = number(&self.text[next..]) {
                joins_next_line = false;
                has_number = true;
                end = next + length;
                while let Some(next) = self.attempt(|groups| groups.group(end, holds)) {
                    end = next;
                }
            }
        }
        let rest = &self.text[if groups == 0 && !has_number {
            skip_spaces(self.text, end)
        } else {
            end
        }..];
        let unclosed = rest.starts_with('{') && (takes_more || groups == 0);
        let is_complete = groups >= required_arguments(name)
            && !unclosed
            && self.skipped <= MAX_GROUP_DEPTH
            // Without the label in brackets, this command is unknown.
            && (name != "hyperref" || has_options);
        is_complete.then_some(Invocation {
            end,
            joins_next_line,
        })
    }

    /// The command `name` with its arguments, if complete. Its name ends at `at`.
    fn command(&mut self, name: &str, at: usize) -> Option<Invocation> {
        let starred = self.after_star(at);
        let end = if SWITCHES.contains(&name) || crate::latex::is_symbol(name) {
            let next = self.skip_line_end(starred);
            if self.text[starred..].starts_with("{}") {
                starred + 2
            } else if takes_number(name)
                && let Some(length) = number(&self.text[next..])
            {
                next + length
            } else {
                starred
            }
        } else if FONT_SWITCHES.contains(&name) {
            self.switched_text(at)?
        } else if ACCENTS.contains(&name) {
            self.accent(starred)
        } else if VERBATIM_COMMANDS.contains(&name) {
            self.verbatim(name, at)?
        } else if name == "item" {
            // A group after an item is its text.
            let mut end = starred;
            while let Some(next) = {
                let next = self.skip_line_end(end);
                self.attempt(|groups| groups.balanced(next, '[', ']', GroupText::Any))
            } {
                end = next;
            }
            end
        } else {
            return self.invocation(name, starred);
        };
        Some(Invocation {
            end,
            joins_next_line: false,
        })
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
        if matches!(name, "begin" | "end" | "def" | "let") || BLOCK_COMMANDS.contains(&name) {
            return None;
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
fn command(text: &str) -> Option<(&str, usize)> {
    let rest = text.strip_prefix('\\')?;
    let length = rest
        .find(|ch: char| !ch.is_alphabetic())
        .unwrap_or(rest.len());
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

/// A command usable inside a paragraph, with its arguments.
pub(crate) fn inline_command(text: &str) -> Option<usize> {
    inline_invocation(text).map(|parsed| parsed.end)
}

fn inline_invocation(text: &str) -> Option<Invocation> {
    Groups::new(text).inline_invocation(0)
}

/// Return the raw span and consumed length. After options or a star, a single newline
/// joins the command to the next line. Keep it in the raw span if indentation
/// follows it.
pub(super) fn markdown_inline_command(text: &str) -> Option<(usize, usize)> {
    let parsed = inline_invocation(text)?;
    if parsed.joins_next_line
        && let Some(next) = option_continuation(text, parsed.end)
    {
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

/// A definition can occur in an existing Markdown paragraph even though the
/// same command starts a raw block when it opens a paragraph.
pub(super) fn macro_definition_length(text: &str) -> Option<usize> {
    let (name, length) = command(text)?;
    let (_, _, consumed) = macro_definition(name, &text[length..])?;
    Some(length + consumed)
}

/// One environment or stand-alone command.
pub(crate) fn block(text: &str) -> Option<usize> {
    if is_math_environment(text) {
        return None;
    }
    if let Some(length) = environment(text) {
        return Some(length);
    }
    let (name, length) = command(text)?;
    if matches!(name, "begin" | "end" | "let") || INLINE_COMMANDS.contains(&name) {
        return None;
    }
    if name == "def" {
        let open = length + text[length..].find(['{', '\n'])?;
        return Some(open + group(&text[open..], '{', '}')?);
    }
    if matches!(name, "newcommand" | "renewcommand" | "providecommand") {
        return new_command(&text[length..]).map(|(_, _, end)| length + end);
    }
    if !BLOCK_COMMANDS.contains(&name) && required_arguments(name) > 0 {
        return None;
    }
    let mut at = length;
    if matches!(name, "setlength" | "addtolength")
        && let Some((_, target)) = command(&text[at..])
    {
        at += target;
    }
    let end = Groups::new(text).command(name, at)?.end;
    // A label belongs to the heading or caption it follows.
    let tail = skip_spaces(text, end);
    let end = match command(&text[tail..]) {
        Some(("label", length)) if BLOCK_COMMANDS.contains(&name) => {
            let label = Groups::new(text).command("label", tail + length);
            label
                .map(|parsed| parsed.end)
                .filter(|label| text[..*label].ends_with('}'))
                .unwrap_or(end)
        }
        _ => end,
    };
    if BLOCK_COMMANDS.contains(&name) || LEADING_COMMANDS.contains(&name) {
        return Some(end);
    }
    // Any other command has to end its line or lead to one of those.
    let next = skip_spaces(text, end);
    let rest = &text[next..];
    if rest.is_empty() || rest.starts_with('\n') {
        return Some(end);
    }
    let (following, _) = command(rest)?;
    let is_block = BLOCK_COMMANDS.contains(&following) && following != "documentclass"
        || LEADING_COMMANDS.contains(&following)
        || matches!(
            following,
            "def" | "newcommand" | "renewcommand" | "providecommand"
        );
    // Look at the next command only then: there can be any number of others.
    is_block
        .then(|| block(rest))
        .flatten()
        .map(|length| next + length)
}

/// Whether the rest of the document belongs to the command at the start of `text`.
pub(super) fn starts_document(text: &str) -> bool {
    command(text).is_some_and(|(name, _)| name == "documentclass")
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

pub(super) fn markdown_block(text: &str) -> Option<usize> {
    let end = block(text)?;
    if option_continuation(text, end).is_some()
        && command(text).is_some_and(|(name, _)| !LEADING_COMMANDS.contains(&name))
        && inline_invocation(text).is_some_and(|parsed| parsed.joins_next_line && parsed.end == end)
    {
        return None;
    }
    Some(end)
}

/// Record the macros defined by raw TeX source.
pub(super) fn collect_macros(text: &str, macros: &mut Macros) {
    let mut at = 0;
    while let Some(offset) = text[at..].find('\\') {
        at += offset;
        let Some((name, length)) = command(&text[at..]) else {
            at += 1 + text[at + 1..].chars().next().map_or(0, char::len_utf8);
            continue;
        };
        at += length;
        if let Some((target, definition, end)) = macro_definition(name, &text[at..]) {
            if name != "providecommand" || !macros.contains_key(&target) {
                macros.insert(target, definition);
            }
            at += end;
        }
    }
}

fn macro_definition(name: &str, text: &str) -> Option<(String, Macro, usize)> {
    match name {
        "newcommand" | "renewcommand" | "providecommand" => new_command(text),
        "def" => {
            let target_start = skip_spaces(text, 0);
            let (target, length) = command(&text[target_start..])?;
            let parameters = target_start + length;
            let opening = parameters + text[parameters..].find(['{', '\n'])?;
            let body = group(&text[opening..], '{', '}')?;
            let definition = Macro {
                arguments: text[parameters..opening].matches('#').count(),
                default: None,
                body: text[opening + 1..opening + body - 1].to_owned(),
            };
            Some((target.to_owned(), definition, opening + body))
        }
        _ => None,
    }
}

fn new_command(text: &str) -> Option<(String, Macro, usize)> {
    let mut at = skip_spaces(text, Groups::new(text).after_star(0));
    let target = if text[at..].starts_with('{') {
        let length = group(&text[at..], '{', '}')?;
        let name = text[at + 1..at + length - 1].trim().strip_prefix('\\')?;
        at += length;
        name
    } else {
        let (name, length) = command(&text[at..])?;
        at += length;
        name
    };
    let mut arguments = 0;
    let mut default = None;
    at = skip_spaces(text, at);
    if let Some(length) = group(&text[at..], '[', ']') {
        arguments = text[at + 1..at + length - 1].trim().parse().ok()?;
        at = skip_spaces(text, at + length);
        if let Some(length) = group(&text[at..], '[', ']') {
            default = Some(text[at + 1..at + length - 1].to_owned());
            at = skip_spaces(text, at + length);
        }
    }
    let length = group(&text[at..], '{', '}')?;
    let definition = Macro {
        arguments: arguments.min(9),
        default,
        body: text[at + 1..at + length - 1].to_owned(),
    };
    Some((target.to_owned(), definition, at + length))
}

/// Expand document-defined macros in TeX source.
pub(super) fn expand(text: &str, macros: &Macros) -> String {
    if macros.is_empty() || !text.contains('\\') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut pending = text.to_owned();
    let mut at = 0;
    let mut replacements = 0;
    let mut after_control_word = false;
    while let Some(offset) = pending[at..].find('\\') {
        after_control_word &= offset == 0;
        out.push_str(&pending[at..at + offset]);
        at += offset;
        let rest = &pending[at..];
        let (name, length) = command(rest).unwrap_or_else(|| {
            let escaped = rest[1..].chars().next().map_or(0, char::len_utf8);
            ("", 1 + escaped)
        });
        let Some(definition) = macros
            .get(name)
            .filter(|_| replacements < MAX_REPLACEMENTS && out.len() < MAX_EXPANDED_BYTES)
        else {
            out.push_str(&rest[..length]);
            at += length;
            after_control_word = !name.is_empty();
            continue;
        };
        replacements += 1;
        let Some(next) = substitute(definition, &rest[length..]) else {
            out.push_str(rest);
            return out;
        };
        if after_control_word && next.starts_with(char::is_alphabetic) {
            out.push(' ');
            after_control_word = false;
        }
        pending = next;
        at = 0;
    }
    out.push_str(&pending[at..]);
    out
}

/// Expand macros in a raw block, leaving definitions as written.
pub(super) fn expand_uses(text: &str, macros: &Macros) -> String {
    if macros.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    let mut at = 0;
    while let Some(offset) = text[at..].find('\\') {
        at += offset;
        let Some((name, length)) = command(&text[at..]) else {
            at += 1 + text[at + 1..].chars().next().map_or(0, char::len_utf8);
            continue;
        };
        if let Some((.., end)) = macro_definition(name, &text[at + length..]) {
            out.push_str(&expand(&text[from..at], macros));
            from = at + length + end;
            out.push_str(&text[at..from]);
            at = from;
        } else {
            at += length;
        }
    }
    out.push_str(&expand(&text[from..], macros));
    out
}

/// What a place in TeX source comes after.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Place {
    Text,
    Backslash,
    ControlWord,
}

impl Place {
    fn after(self, ch: char) -> Self {
        match (self, ch) {
            (Self::Backslash | Self::ControlWord, ch) if ch.is_alphabetic() => Self::ControlWord,
            (Self::Text | Self::ControlWord, '\\') => Self::Backslash,
            _ => Self::Text,
        }
    }
}

fn substitute(definition: &Macro, text: &str) -> Option<String> {
    // Only single-digit argument references are substituted, but all declared
    // arguments are still consumed.
    let mut values = [""; 9];
    let mut count = 0;
    let mut at = 0;
    if let Some(default) = &definition.default {
        values[0] = match group(text, '[', ']') {
            Some(length) => {
                at = length;
                &text[1..length - 1]
            }
            None => default,
        };
        count = 1;
    }
    for index in count..definition.arguments {
        let next = skip_spaces(text, at);
        let value = if let Some(length) = group(&text[next..], '{', '}') {
            at = next + length;
            &text[next + 1..at - 1]
        } else if let Some((_, length)) = command(&text[next..]) {
            at = next + length;
            &text[next..at]
        } else if let Some(ch) = text[next..].chars().next() {
            at = next + ch.len_utf8();
            &text[next..at]
        } else {
            break;
        };
        if let Some(slot) = values.get_mut(index) {
            *slot = value;
        }
    }
    let mut tail = &text[at..];
    // The spaces after its name belong to a macro without arguments, unless
    // nothing follows them.
    let next = tail.trim_start_matches([' ', '\t']);
    if at == 0 && !next.is_empty() {
        tail = next;
    }
    let pieces = || substitution_pieces(&definition.body, &values);
    let limit = MAX_EXPANDED_BYTES.checked_sub(tail.len())?;
    let mut bytes = 0_usize;
    let mut place = Place::Text;
    for piece in pieces() {
        if piece.len() > limit - bytes {
            return None;
        }
        place = piece.chars().fold(place, Place::after);
        bytes += piece.len();
    }
    // Keep what follows from joining a control word at the end of the body.
    let separate = place == Place::ControlWord && tail.starts_with(char::is_alphanumeric);
    let bytes = bytes + usize::from(separate);
    if bytes > limit || !crate::repetition::may_copy(bytes) {
        return None;
    }
    let mut out = String::with_capacity(bytes + tail.len());
    out.extend(pieces());
    if separate {
        out.push(' ');
    }
    out.push_str(tail);
    Some(out)
}

/// The body with its parameters replaced. A backslash or another number sign
/// before the number sign of a parameter makes it text, and a space keeps an
/// argument from joining a control word before it.
fn substitution_pieces<'a>(body: &'a str, values: &'a [&str; 9]) -> impl Iterator<Item = &'a str> {
    let mut at = 0;
    let mut place = Place::Text;
    let mut held = None;
    std::iter::from_fn(move || {
        if let Some(value) = held.take() {
            return Some(value);
        }
        let rest = &body[at..];
        let ch = rest.chars().next()?;
        let next = rest[ch.len_utf8()..].chars().next();
        let index = next
            .filter(|_| ch == '#')
            .and_then(|next| next.to_digit(10));
        let piece = if let Some(index) = index {
            at += 2;
            index
                .checked_sub(1)
                .map_or("", |index| values[index as usize])
        } else {
            let is_pair = ch == '\\' || (ch == '#' && next == Some('#'));
            let pair = next.filter(|_| is_pair).map_or(0, char::len_utf8);
            let length = ch.len_utf8() + pair;
            at += length;
            &rest[..length]
        };
        let joins = index.is_some()
            && place == Place::ControlWord
            && piece.starts_with(char::is_alphanumeric);
        place = piece
            .chars()
            .fold(if joins { Place::Text } else { place }, Place::after);
        if joins {
            held = Some(piece);
            return Some(" ");
        }
        Some(piece)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repetition::CopyBudget;

    #[test]
    fn open_groups_take_linear_time() {
        for unit in [
            "\\foo{",
            "\\foo{a\n\n",
            "a \\foo{b\n\n",
            "\\foo[",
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
        let nested = |depth: usize| format!("{}{}", "{".repeat(depth), "}".repeat(depth));
        assert_eq!(group(&nested(256), '{', '}'), Some(512));
        assert_eq!(group(&nested(257), '{', '}'), None);
    }

    #[test]
    fn macro_expansion_checks_substituted_bytes_and_separator_before_copying() {
        let macros = Macros::from([(
            "loc".into(),
            Macro {
                arguments: 1,
                default: None,
                body: r"\relax#1\x".into(),
            },
        )]);
        let source = r"\loc{west}quay";
        let refused = CopyBudget::new(13);
        assert_eq!(refused.clone().within(|| expand(source, &macros)), source);
        assert!(refused.is_exceeded(), "both separators also use a byte");
        let accepted = CopyBudget::new(14);
        assert_eq!(
            accepted.clone().within(|| expand(source, &macros)),
            r"\relax west\x quay"
        );
        assert!(!accepted.is_exceeded());
    }
}
