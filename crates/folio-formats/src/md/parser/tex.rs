//! Raw TeX recognition and expansion of macros defined in the document.
use std::collections::HashMap;

/// Total macro replacements allowed for one expansion.
const MAX_REPLACEMENTS: usize = 2000;
const MAX_EXPANDED_BYTES: usize = 1024 * 1024;

/// Commands that end a paragraph wherever they appear.
const BLOCK_COMMANDS: &[&str] = &[
    "addcontentsline",
    "author",
    "bibliography",
    "bibliographystyle",
    "caption",
    "chapter",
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
    "par",
    "paragraph",
    "part",
    "providecommand",
    "raggedright",
    "renewcommand",
    "renewenvironment",
    "section",
    "strut",
    "subparagraph",
    "subsection",
    "subsubsection",
    "subtitle",
    "title",
    "usepackage",
];

/// Commands that form a block even when text follows on the same line.
const LEADING_COMMANDS: &[&str] = &[
    "address",
    "clearpage",
    "closing",
    "hspace",
    "input",
    "newpage",
    "opening",
    "pagebreak",
    "signature",
    "subfile",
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
    ("ac", 1),
    ("acs", 1),
    ("addtocounter", 2),
    ("author", 1),
    ("autocite", 1),
    ("bibliography", 1),
    ("caption", 1),
    ("chapter", 1),
    ("cite", 1),
    ("citep", 1),
    ("citet", 1),
    ("colorbox", 2),
    ("date", 1),
    ("documentclass", 1),
    ("emph", 1),
    ("enquote", 1),
    ("ensuremath", 1),
    ("footnote", 1),
    ("footnotetext", 1),
    ("gls", 1),
    ("hl", 1),
    ("href", 2),
    ("hyperlink", 2),
    ("hyperref", 2),
    ("hypertarget", 2),
    ("includegraphics", 1),
    ("label", 1),
    ("lstinline", 1),
    ("newtheorem", 1),
    ("nocite", 1),
    ("num", 1),
    ("paragraph", 1),
    ("parbox", 2),
    ("parencite", 1),
    ("part", 1),
    ("section", 1),
    ("si", 1),
    ("SI", 2),
    ("sout", 1),
    ("st", 1),
    ("subparagraph", 1),
    ("subsection", 1),
    ("subsubsection", 1),
    ("subtitle", 1),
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

/// Commands whose arguments cannot hold a blank line. Those of any other command
/// can, as Pandoc was seen to read them.
const PROSE_COMMANDS: &[&str] = &[
    "addtocounter",
    "autocite",
    "caption",
    "chapter",
    "cite",
    "citep",
    "citet",
    "date",
    "documentclass",
    "emph",
    "enquote",
    "hl",
    "hyperref",
    "newtheorem",
    "nocite",
    "paragraph",
    "parbox",
    "parencite",
    "part",
    "section",
    "sout",
    "st",
    "subparagraph",
    "subsection",
    "subsubsection",
    "subtitle",
    "textbf",
    "textcite",
    "textit",
    "textrm",
    "textsc",
    "textsf",
    "textsubscript",
    "textsuperscript",
    "texttt",
    "underline",
];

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
    "huge",
    "large",
    "newline",
    "normalsize",
    "ps",
    "scriptsize",
    "small",
    "tiny",
    "today",
    "vfil",
    "vfill",
    "vfilneg",
];

fn required_arguments(name: &str) -> usize {
    REQUIRED_ARGUMENTS
        .iter()
        .find(|(command, _)| *command == name)
        .map_or(0, |(_, count)| *count)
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
    /// Text that Pandoc reads as inlines: no blank line and no environment.
    Prose,
}

fn balanced(text: &str, open: char, close: char, holds: GroupText) -> Option<usize> {
    if !text.starts_with(open) {
        return None;
    }
    let mut depth = 0usize;
    let mut chars = text.char_indices();
    let mut blank = false;
    while let Some((index, ch)) = chars.next() {
        match ch {
            '\\' => {
                if holds == GroupText::Prose
                    && depth == 1
                    && matches!(command(&text[index..]), Some(("begin" | "end", _)))
                {
                    return None;
                }
                chars.next();
            }
            '\n' if blank && holds != GroupText::Any => return None,
            '\n' => blank = true,
            _ if ch == open && depth == MAX_GROUP_DEPTH => return None,
            _ if ch == open => depth += 1,
            _ if ch == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(index + ch.len_utf8());
                }
            }
            _ => {}
        }
        if !super::scan::is_space(ch) {
            blank = false;
        }
    }
    None
}

/// Name of the control sequence at the start of `text`, and its length.
fn command(text: &str) -> Option<(&str, usize)> {
    let rest = text.strip_prefix('\\')?;
    let length = rest
        .find(|ch: char| !ch.is_alphabetic())
        .unwrap_or(rest.len());
    (length > 0).then(|| (&rest[..length], 1 + length))
}

/// The end of the arguments from `at` on. Once a command has the `expected`
/// groups, only more groups can follow, with no space before them.
fn arguments(text: &str, mut at: usize, expected: usize, holds: GroupText) -> (usize, usize, bool) {
    let start = at;
    let mut groups = 0;
    let mut has_options = false;
    let options = match holds {
        GroupText::Any => GroupText::Any,
        GroupText::Lines | GroupText::Prose => GroupText::Lines,
    };
    loop {
        let is_open = groups < expected.max(1);
        let next = if is_open { skip_spaces(text, at) } else { at };
        let length = if let Some(length) = balanced(&text[next..], '{', '}', holds) {
            groups += 1;
            length
        } else if is_open && let Some(length) = balanced(&text[next..], '[', ']', options) {
            has_options = true;
            length
        } else if groups == 0 && at > start {
            // Options without a group take the space after them.
            return (next, groups, has_options);
        } else {
            return (at, groups, has_options);
        };
        at = next + length;
    }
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
    options_only: bool,
}

/// Length of the control sequence with its arguments, when complete.
fn invocation(text: &str, name: &str, length: usize) -> Option<Invocation> {
    let starred = length + usize::from(text[length..].starts_with('*'));
    if SWITCHES.contains(&name) || crate::latex::is_symbol(name) {
        let empty_group = text[starred..].starts_with("{}");
        return Some(Invocation {
            end: starred + if empty_group { 2 } else { 0 },
            options_only: false,
        });
    }
    let required = required_arguments(name);
    let expected = match name {
        "newcommand" | "renewcommand" | "providecommand" | "DeclareMathOperator" => 2,
        "newenvironment" | "renewenvironment" => 3,
        _ => required,
    };
    let holds = if PROSE_COMMANDS.contains(&name) {
        GroupText::Prose
    } else {
        GroupText::Any
    };
    let (end, groups, has_options) = arguments(text, starred, expected, holds);
    let unclosed = if groups == 0 {
        text[skip_spaces(text, end)..].starts_with('{')
    } else {
        text[end..].starts_with('{')
    };
    (groups >= required && !unclosed).then_some(Invocation {
        end,
        options_only: groups == 0 && has_options,
    })
}

/// A command usable inside a paragraph, with its arguments.
pub(crate) fn inline_command(text: &str) -> Option<usize> {
    inline_invocation(text).map(|parsed| parsed.end)
}

fn inline_invocation(text: &str) -> Option<Invocation> {
    if is_math_environment(text) {
        return Some(Invocation {
            end: environment(text)?,
            options_only: false,
        });
    }
    let (name, length) = command(text)?;
    if matches!(name, "begin" | "end" | "def" | "let") || BLOCK_COMMANDS.contains(&name) {
        return None;
    }
    let mut parsed = invocation(text, name, length)?;
    let end = parsed.end;
    let digits = text[end..].bytes().take_while(u8::is_ascii_digit).count();
    // Without arguments, blanks after a control word belong to it.
    if digits > 0 && end == length {
        parsed.end += if text[end..].starts_with('0') {
            1
        } else {
            digits
        };
    } else if end == length + usize::from(text[length..].starts_with('*')) {
        parsed.end = skip_spaces(text, end);
    }
    Some(parsed)
}

/// Return the raw span and consumed length. After options, a single newline
/// joins the command to the next line. Keep it in the raw span if indentation
/// follows it.
pub(super) fn markdown_inline_command(text: &str) -> Option<(usize, usize)> {
    let parsed = inline_invocation(text)?;
    if parsed.options_only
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
    let end = invocation(text, name, at)?.end;
    // A label belongs to the heading or caption it follows.
    let tail = skip_spaces(text, end);
    let end = match command(&text[tail..]) {
        Some(("label", length)) if BLOCK_COMMANDS.contains(&name) => {
            tail + invocation(&text[tail..], "label", length)?.end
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
    let is_block = BLOCK_COMMANDS.contains(&following)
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
        && inline_invocation(text).is_some_and(|parsed| parsed.options_only && parsed.end == end)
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
    let mut at = skip_spaces(text, usize::from(text.starts_with('*')));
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
    while let Some(offset) = pending[at..].find('\\') {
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
            continue;
        };
        replacements += 1;
        let Some(next) = substitute(definition, &rest[length..]) else {
            out.push_str(rest);
            return out;
        };
        pending = next;
        at = 0;
    }
    out.push_str(&pending[at..]);
    out
}

/// Expand macros in a raw block, leaving definitions themselves as written.
pub(super) fn expand_uses(text: &str, macros: &Macros) -> String {
    let defines = ["newcommand", "renewcommand", "providecommand", "def"];
    if command(text).is_some_and(|(name, _)| defines.contains(&name)) {
        return text.to_owned();
    }
    expand(text, macros)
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
    let tail = &text[at..];
    let pieces = || substitution_pieces(&definition.body, &values);
    let ascii_letters = |piece: &str| piece.bytes().all(|byte| byte.is_ascii_alphabetic());
    let limit = MAX_EXPANDED_BYTES.checked_sub(tail.len())?;
    let mut bytes = 0_usize;
    let mut separate = tail.starts_with(|ch: char| ch.is_ascii_alphabetic());
    for piece in pieces().filter(|piece| !piece.is_empty()) {
        if piece.len() > limit - bytes {
            return None;
        }
        separate = separate
            && if bytes == 0 {
                piece.strip_prefix('\\').is_some_and(ascii_letters)
            } else {
                ascii_letters(piece)
            };
        bytes += piece.len();
    }
    // Keep a following letter from joining a control word in the body.
    let separate = separate && bytes != 0;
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

fn substitution_pieces<'a>(body: &'a str, values: &'a [&str; 9]) -> impl Iterator<Item = &'a str> {
    let mut chars = body.char_indices().peekable();
    std::iter::from_fn(move || {
        let (start, ch) = chars.next()?;
        if ch == '#'
            && let Some(index) = chars.peek().and_then(|(_, ch)| ch.to_digit(10))
        {
            chars.next();
            Some(
                index
                    .checked_sub(1)
                    .map_or("", |index| values[index as usize]),
            )
        } else {
            Some(&body[start..start + ch.len_utf8()])
        }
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
                body: r"\#1".into(),
            },
        )]);
        let source = r"\loc{west}quay";
        let refused = CopyBudget::new(5);
        assert_eq!(refused.clone().within(|| expand(source, &macros)), source);
        assert!(refused.is_exceeded(), "the separator also uses a byte");
        let accepted = CopyBudget::new(6);
        assert_eq!(
            accepted.clone().within(|| expand(source, &macros)),
            r"\west quay"
        );
        assert!(!accepted.is_exceeded());
    }
}
