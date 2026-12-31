//! The regular expressions of syntax definitions, as Pandoc 3.14 was observed
//! to read them: possessive quantifiers, branch resets, recursion and
//! look-behinds of any length. A pattern sees only the text after the position
//! where the match is tried; one that begins with `^` or `\b` is not even tried
//! at a position that does not begin the line or a word. Matching is a
//! backtracking search that counts its steps.

use regex_automata::meta::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

/// How deep groups may be nested in a pattern.
const MAX_NESTING: usize = 100;
/// Length of a compiled pattern, which repeats what has a count.
const MAX_OPERATIONS: usize = 20_000;
/// Positions that a match may have to return to.
const MAX_ALTERNATIVES: usize = 2_000_000;
/// Look-arounds and atomic groups that may be open in a match.
const MAX_ACTIVE: usize = 200;
/// The bytes that a repeated character set reads count as steps at this rate.
const BYTES_PER_STEP: usize = 8;
const UNSET: usize = usize::MAX;

/// The match would take more steps or memory than it may.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct TooLong;

/// A compiled pattern.
#[derive(Debug)]
pub(super) struct Pattern {
    operations: Vec<Operation>,
    sets: Vec<Set>,
    /// Two for each group, then one for each loop.
    slots: usize,
    groups: usize,
    first: FirstCharacters,
    needs: Option<Need>,
    /// See `searches_line`.
    searches_line: bool,
}

/// What must hold where a pattern is tried.
#[derive(Clone, Copy, Debug)]
enum Need {
    LineStart,
    WordBoundary,
}

/// The characters that text a rule matches can begin with.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct FirstCharacters {
    ascii: u128,
    others: bool,
}

impl FirstCharacters {
    pub(super) const ANY: Self = Self {
        ascii: u128::MAX,
        others: true,
    };

    pub(super) fn insert(&mut self, character: char) {
        if character.is_ascii() {
            self.ascii |= 1 << u32::from(character);
        } else {
            self.others = true;
        }
    }

    /// Insert a character, and its other case if case does not count.
    pub(super) fn insert_with_case(&mut self, character: char, ignore_case: bool) {
        self.insert(character);
        if ignore_case {
            // The Kelvin sign is a K in another case.
            self.others = true;
            self.insert(lowercase(character));
            self.insert(uppercase(character));
        }
    }

    pub(super) fn contains(self, character: char) -> bool {
        if character.is_ascii() {
            self.ascii & (1 << u32::from(character)) != 0
        } else {
            self.others
        }
    }

    pub(super) fn union(self, other: Self) -> Self {
        Self {
            ascii: self.ascii | other.ascii,
            others: self.others || other.others,
        }
    }
}

/// What a match at the start of a text found.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Found {
    pub(super) length: usize,
    /// The text of each group, the whole match first.
    pub(super) groups: Vec<Option<(usize, usize)>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Greed {
    Greedy,
    Lazy,
    Possessive,
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    /// The flag says that case does not count.
    Character(char, bool),
    Set(Set),
    LineStart,
    LineEnd,
    SearchStart,
    WordBoundary(bool),
    Group(usize, Box<Node>),
    Sequence(Vec<Node>),
    Choice(Vec<Node>),
    Repeat(Box<Node>, u32, Option<u32>, Greed),
    Look {
        behind: bool,
        negative: bool,
        inner: Box<Node>,
    },
    Atomic(Box<Node>),
    Reference(usize, bool),
    /// The text of a group of the pattern with which the context was entered.
    Captured(usize, bool),
    /// The pattern of a group again; that of group 0 is the whole pattern.
    Call(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Class {
    Word,
    Digit,
    Space,
    Horizontal,
    /// A general category of Unicode by its name.
    Category(&'static str),
    /// A property that is not a general category, which no character has.
    Unknown,
    Alphabetic,
    Alphanumeric,
    Uppercase,
    Lowercase,
    Punctuation,
    Graphic,
    Printable,
    Control,
    HexDigit,
    Ascii,
}

const CATEGORIES: [&str; 37] = [
    "C", "Cc", "Cf", "Cn", "Co", "Cs", "L", "Ll", "Lm", "Lo", "Lt", "Lu", "M", "Mc", "Me", "Mn",
    "N", "Nd", "Nl", "No", "P", "Pc", "Pd", "Pe", "Pf", "Pi", "Po", "Ps", "S", "Sc", "Sk", "Sm",
    "So", "Z", "Zl", "Zp", "Zs",
];

fn has_category(category: &'static str, character: char) -> bool {
    static MATCHERS: OnceLock<HashMap<&'static str, Option<Regex>>> = OnceLock::new();
    let matchers = MATCHERS.get_or_init(|| {
        CATEGORIES
            .iter()
            .map(|name| (*name, Regex::new(&format!("^\\p{{{name}}}$")).ok()))
            .collect()
    });
    let matcher = matchers.get(category).and_then(Option::as_ref);
    matcher.is_some_and(|matcher| matcher.is_match(character.encode_utf8(&mut [0; 4]).as_bytes()))
}

/// Letters and numbers, without marks.
pub(super) fn is_alphanumeric(character: char) -> bool {
    if character.is_ascii() {
        return character.is_ascii_alphanumeric();
    }
    character.is_numeric() || character.is_alphabetic() && has_category("L", character)
}

/// What `\w` stands for.
pub(super) fn is_word(character: char) -> bool {
    character == '_'
        || is_alphanumeric(character)
        || !character.is_ascii() && has_category("Pc", character)
}

fn is_space(character: char) -> bool {
    matches!(character, '\t'..='\r' | ' ')
        || !character.is_ascii() && character != '\u{85}' && has_category("Zs", character)
}

impl Class {
    fn contains(self, character: char) -> bool {
        match self {
            Self::Word => is_word(character),
            Self::Digit => character.is_ascii_digit(),
            Self::Space => is_space(character),
            Self::Horizontal => character == '\t' || has_category("Zs", character),
            Self::Category(category) => has_category(category, character),
            Self::Unknown => false,
            Self::Alphabetic => {
                character.is_ascii_alphabetic()
                    || !character.is_ascii() && has_category("L", character)
            }
            Self::Alphanumeric => is_alphanumeric(character),
            Self::Uppercase => has_category("Lu", character) || has_category("Lt", character),
            Self::Lowercase => has_category("Ll", character),
            Self::Punctuation => has_category("P", character),
            Self::Graphic => is_printable(character) && !is_space(character),
            Self::Printable => is_printable(character),
            Self::Control => character.is_control(),
            Self::HexDigit => character.is_ascii_hexdigit(),
            Self::Ascii => character.is_ascii(),
        }
    }

    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "alpha" => Self::Alphabetic,
            "digit" => Self::Digit,
            "alnum" => Self::Alphanumeric,
            "upper" => Self::Uppercase,
            "lower" => Self::Lowercase,
            "space" => Self::Space,
            "blank" => Self::Horizontal,
            "punct" => Self::Punctuation,
            "graph" => Self::Graphic,
            "print" => Self::Printable,
            "cntrl" => Self::Control,
            "xdigit" => Self::HexDigit,
            "ascii" => Self::Ascii,
            "word" => Self::Word,
            _ => return None,
        })
    }
}

fn is_printable(character: char) -> bool {
    !(has_category("C", character) || matches!(character, '\u{2028}' | '\u{2029}'))
}

#[derive(Clone, Copy, Debug)]
enum Member {
    Range(char, char),
    /// The flag says that the characters outside the class are meant.
    Class(Class, bool),
}

#[derive(Clone, Debug)]
struct Set {
    members: Vec<Member>,
    negative: bool,
    ignore_case: bool,
    /// The answers for ASCII characters.
    ascii: u128,
}

impl Set {
    fn new(members: Vec<Member>, negative: bool, ignore_case: bool) -> Self {
        let mut set = Self {
            members,
            negative,
            ignore_case,
            ascii: 0,
        };
        for byte in 0..128_u8 {
            if set.finds(char::from(byte)) {
                set.ascii |= 1 << byte;
            }
        }
        set
    }

    fn finds(&self, character: char) -> bool {
        let has = |character: char| {
            self.members.iter().any(|member| match member {
                Member::Range(first, last) => (*first..=*last).contains(&character),
                Member::Class(class, negative) => class.contains(character) != *negative,
            })
        };
        let found = has(character)
            || self.ignore_case && (has(lowercase(character)) || has(uppercase(character)));
        found != self.negative
    }

    fn contains(&self, character: char) -> bool {
        if character.is_ascii() {
            self.ascii & (1 << u32::from(character)) != 0
        } else {
            self.finds(character)
        }
    }

    /// Whether it is that of `.`.
    fn has_all(&self) -> bool {
        !self.negative && matches!(self.members[..], [Member::Range('\0', char::MAX)])
    }

    fn first(&self) -> FirstCharacters {
        let is_ascii = !self.negative
            && !self.ignore_case
            && self.members.iter().all(|member| {
                matches!(
                    member,
                    Member::Range(_, '\0'..='\x7f')
                        | Member::Class(Class::Digit | Class::HexDigit | Class::Ascii, false)
                )
            });
        FirstCharacters {
            ascii: self.ascii,
            others: !is_ascii,
        }
    }
}

fn lowercase(character: char) -> char {
    character.to_lowercase().next().unwrap_or(character)
}

fn uppercase(character: char) -> char {
    let mut upper = character.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(upper), None) => upper,
        _ => character,
    }
}

#[derive(Clone, Copy)]
struct Flags {
    ignore_case: bool,
    /// Quantifiers are lazy unless a `?` follows them.
    swap_greed: bool,
}

struct Parser<'p> {
    rest: std::str::Chars<'p>,
    flags: Flags,
    groups: usize,
    depth: usize,
    /// Whether `%1` stands for captured text.
    is_dynamic: bool,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.rest.clone().next()
    }

    fn take(&mut self, text: &str) -> bool {
        match self.rest.as_str().strip_prefix(text) {
            Some(rest) => {
                self.rest = rest.chars();
                true
            }
            None => false,
        }
    }

    /// Branches up to the end of a group. With `resets`, each branch counts
    /// its groups from the same number.
    fn choice(&mut self, resets: bool) -> Option<Node> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return None;
        }
        // An option in a group holds up to the group's end.
        let flags = self.flags;
        let start = self.groups;
        let mut most = start;
        let mut branches = Vec::new();
        loop {
            if resets {
                self.groups = start;
            }
            branches.push(self.sequence()?);
            most = most.max(self.groups);
            if !self.take("|") {
                break;
            }
        }
        self.groups = most;
        self.flags = flags;
        self.depth -= 1;
        if branches.len() == 1 {
            return branches.pop();
        }
        Some(Node::Choice(branches))
    }

    fn sequence(&mut self) -> Option<Node> {
        let mut nodes = Vec::new();
        while !matches!(self.peek(), None | Some('|' | ')')) {
            let node = self.atom()?;
            nodes.push(self.quantified(node)?);
        }
        match nodes.len() {
            0 => Some(Node::Empty),
            1 => nodes.pop(),
            _ => Some(Node::Sequence(nodes)),
        }
    }

    fn atom(&mut self) -> Option<Node> {
        let is_quantifier = self.count().is_some();
        let character = self.rest.next()?;
        Some(match character {
            '.' => Node::Set(Set::new(vec![Member::Range('\0', char::MAX)], false, false)),
            '^' => Node::LineStart,
            '$' => Node::LineEnd,
            '*' | '+' | '?' => return None,
            '{' if is_quantifier => return None,
            '(' => return self.group(),
            '[' => return self.set(),
            '\\' => return self.escape(),
            '%' if self.is_dynamic && self.peek().is_some_and(|digit| digit.is_ascii_digit()) => {
                let group = self.rest.next()?.to_digit(10)?;
                Node::Captured(group as usize, self.flags.ignore_case)
            }
            character => Node::Character(character, self.flags.ignore_case),
        })
    }

    fn quantified(&mut self, node: Node) -> Option<Node> {
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => match self.count() {
                Some((length, min, max)) => {
                    // The closing brace is taken below.
                    for _ in 1..length {
                        self.rest.next();
                    }
                    (min, max)
                }
                None => return Some(node),
            },
            _ => return Some(node),
        };
        self.rest.next();
        if max.is_some_and(|max| max < min)
            || matches!(
                node,
                Node::LineStart | Node::LineEnd | Node::SearchStart | Node::WordBoundary(_)
            )
        {
            return None;
        }
        let greed = if self.take("+") {
            Greed::Possessive
        } else if self.take("?") != self.flags.swap_greed {
            Greed::Lazy
        } else {
            Greed::Greedy
        };
        let is_repeated = matches!(self.peek(), Some('*' | '+' | '?')) || self.count().is_some();
        (!is_repeated).then(|| Node::Repeat(Box::new(node), min, max, greed))
    }

    /// The length of `{2}`, `{2,}`, `{2,5}` or `{,5}` here, with its limits.
    fn count(&self) -> Option<(usize, u32, Option<u32>)> {
        let inner = self.rest.as_str().strip_prefix('{')?;
        let inner = &inner[..inner.find('}')?];
        let number = |text: &str| {
            let is_number = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
            is_number.then(|| text.parse::<u32>().unwrap_or(u32::MAX))
        };
        let (min, max) = match inner.split_once(',') {
            None => {
                let count = number(inner)?;
                (count, Some(count))
            }
            Some(("", max)) => (0, Some(number(max)?)),
            Some((min, "")) => (number(min)?, None),
            Some((min, max)) => (number(min)?, Some(number(max)?)),
        };
        Some((inner.len() + 2, min, max))
    }

    fn group(&mut self) -> Option<Node> {
        if !self.take("?") {
            self.groups += 1;
            let group = self.groups;
            let inner = self.closed_choice(false)?;
            return Some(Node::Group(group, Box::new(inner)));
        }
        let look = [
            ("=", false, false),
            ("!", false, true),
            ("<=", true, false),
            ("<!", true, true),
        ];
        for (sign, behind, negative) in look {
            if self.take(sign) {
                let inner = Box::new(self.closed_choice(false)?);
                return Some(Node::Look {
                    behind,
                    negative,
                    inner,
                });
            }
        }
        if self.take(":") {
            return self.closed_choice(false);
        }
        if self.take(">") {
            return Some(Node::Atomic(Box::new(self.closed_choice(false)?)));
        }
        if self.take("|") {
            return self.closed_choice(true);
        }
        if self.take("R)") {
            return Some(Node::Call(0));
        }
        if self.peek()?.is_ascii_digit() {
            let group = self.number()?;
            return self.take(")").then_some(Node::Call(group));
        }
        self.option_group()
    }

    fn number(&mut self) -> Option<usize> {
        let rest = self.rest.as_str();
        let end = rest
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(rest.len());
        let number = rest[..end].parse().ok()?;
        self.rest = rest[end..].chars();
        Some(number)
    }

    fn closed_choice(&mut self, resets: bool) -> Option<Node> {
        let node = self.choice(resets)?;
        self.take(")").then_some(node)
    }

    /// `i:...)` or `i)` after `(?`.
    fn option_group(&mut self) -> Option<Node> {
        let before = self.flags;
        let mut turns_on = true;
        loop {
            match self.rest.next()? {
                '-' => turns_on = false,
                'i' => self.flags.ignore_case = turns_on,
                'U' => self.flags.swap_greed = turns_on,
                'm' | 's' => {}
                ')' => return Some(Node::Empty),
                ':' => {
                    let node = self.closed_choice(false)?;
                    self.flags = before;
                    return Some(node);
                }
                _ => return None,
            }
        }
    }

    /// What `\x`, a letter for a control character or an escaped mark is, in
    /// a set and outside.
    fn escaped_character(&mut self, letter: char) -> Option<char> {
        Some(match letter {
            'a' => '\x07',
            'f' => '\x0c',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'v' => '\x0b',
            'x' => {
                let rest = self.rest.as_str();
                let (digits, length) = match rest.strip_prefix('{') {
                    Some(inner) => {
                        let end = inner.find('}')?;
                        (&inner[..end], end + 2)
                    }
                    None => (rest.get(..2)?, 2),
                };
                if digits.is_empty() || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
                    return None;
                }
                let code = u32::from_str_radix(digits, 16).ok()?;
                self.rest = rest[length..].chars();
                char::from_u32(code)?
            }
            mark if mark.is_ascii() && !mark.is_ascii_alphanumeric() => mark,
            _ => return None,
        })
    }

    /// Up to `most` octal digits.
    fn octal(&mut self, most: usize) -> char {
        let mut code = 0;
        for _ in 0..most {
            let Some(digit) = self.peek().and_then(|digit| digit.to_digit(8)) else {
                break;
            };
            code = code * 8 + digit;
            self.rest.next();
        }
        char::from_u32(code).unwrap_or('\0')
    }

    fn class(&mut self, letter: char) -> Option<(Class, bool)> {
        let class = match letter.to_ascii_lowercase() {
            'w' => Class::Word,
            'd' => Class::Digit,
            's' => Class::Space,
            'h' => Class::Horizontal,
            'p' => {
                let rest = self.rest.as_str();
                let (name, length) = match rest.strip_prefix('{') {
                    Some(inner) => {
                        let end = inner.find('}')?;
                        (&inner[..end], end + 2)
                    }
                    None => {
                        let length = rest.chars().next()?.len_utf8();
                        (&rest[..length], length)
                    }
                };
                let class = CATEGORIES
                    .iter()
                    .find(|category| **category == name)
                    .map_or(Class::Unknown, |category| Class::Category(category));
                self.rest = rest[length..].chars();
                class
            }
            _ => return None,
        };
        Some((class, letter.is_ascii_uppercase()))
    }

    fn escape(&mut self) -> Option<Node> {
        let letter = self.rest.next()?;
        Some(match letter {
            '0' => Node::Character(self.octal(2), false),
            '1'..='9' => {
                let group = letter.to_digit(10)? as usize;
                Node::Reference(group, self.flags.ignore_case)
            }
            'g' => {
                let is_braced = self.take("{");
                let group = self.number()?;
                if is_braced && !self.take("}") {
                    return None;
                }
                Node::Reference(group, self.flags.ignore_case)
            }
            'b' => Node::WordBoundary(true),
            'B' => Node::WordBoundary(false),
            'A' | 'G' => Node::SearchStart,
            letter => {
                if let Some((class, negative)) = self.class(letter) {
                    Node::Set(Set::new(vec![Member::Class(class, negative)], false, false))
                } else {
                    Node::Character(self.escaped_character(letter)?, self.flags.ignore_case)
                }
            }
        })
    }

    fn set(&mut self) -> Option<Node> {
        let negative = self.take("^");
        let mut members = Vec::new();
        let mut is_first = true;
        loop {
            let character = self.rest.next()?;
            if character == ']' && !is_first {
                break;
            }
            is_first = false;
            // Only in a set can characters be quoted, and none of them starts a range.
            if character == '\\' && self.take("Q") {
                let (quoted, rest) = self.rest.as_str().split_once("\\E")?;
                members.extend(quoted.chars().map(|quoted| Member::Range(quoted, quoted)));
                self.rest = rest.chars();
                continue;
            }
            if character == '['
                && let Some(member) = self.named_class()
            {
                members.push(member);
                continue;
            }
            let first = match self.set_member(character)? {
                Member::Range(first, _) => first,
                class => {
                    members.push(class);
                    continue;
                }
            };
            let after = self.rest.as_str();
            let is_range = after.starts_with('-')
                && !after[1..].starts_with(']')
                && !after[1..].starts_with("\\Q");
            if !is_range {
                members.push(Member::Range(first, first));
                continue;
            }
            self.rest.next();
            let last = self.rest.next()?;
            match self.set_member(last)? {
                Member::Range(last, _) => members.push(Member::Range(first, last)),
                class => {
                    members.push(Member::Range(first, first));
                    members.push(Member::Range('-', '-'));
                    members.push(class);
                }
            }
        }
        Some(Node::Set(Set::new(
            members,
            negative,
            self.flags.ignore_case,
        )))
    }

    /// `:alpha:]` or `:^alpha:]` after a bracket in a set.
    fn named_class(&mut self) -> Option<Member> {
        let inner = self.rest.as_str().strip_prefix(':')?;
        let name = &inner[..inner.find(":]")?];
        let class = Class::named(name.strip_prefix('^').unwrap_or(name))?;
        self.rest = inner[name.len() + 2..].chars();
        Some(Member::Class(class, name.starts_with('^')))
    }

    /// A character of a set, which is a range of one, or a class.
    fn set_member(&mut self, character: char) -> Option<Member> {
        if character != '\\' {
            return Some(Member::Range(character, character));
        }
        let is_octal = self.peek().is_some_and(|digit| digit.is_digit(8));
        let character = if is_octal {
            self.octal(3)
        } else {
            match self.rest.next()? {
                'b' => '\x08',
                letter => {
                    if let Some((class, negative)) = self.class(letter) {
                        return Some(Member::Class(class, negative));
                    }
                    self.escaped_character(letter)?
                }
            }
        };
        Some(Member::Range(character, character))
    }
}

impl Node {
    /// The characters that a match which is not empty can begin with, and
    /// whether the match can be empty.
    fn first(&self) -> (FirstCharacters, bool) {
        let none = FirstCharacters::default();
        match self {
            Self::Empty
            | Self::LineStart
            | Self::LineEnd
            | Self::SearchStart
            | Self::WordBoundary(_)
            | Self::Look { .. } => (none, true),
            Self::Character(character, ignore_case) => {
                let mut first = none;
                first.insert_with_case(*character, *ignore_case);
                (first, false)
            }
            Self::Set(set) => (set.first(), false),
            Self::Group(_, inner) | Self::Atomic(inner) => inner.first(),
            Self::Sequence(nodes) => {
                let mut first = none;
                for node in nodes {
                    let (next, can_be_empty) = node.first();
                    first = first.union(next);
                    if !can_be_empty {
                        return (first, false);
                    }
                }
                (first, true)
            }
            Self::Choice(branches) => branches
                .iter()
                .map(Self::first)
                .fold((none, false), |(all, any_empty), (first, is_empty)| {
                    (all.union(first), any_empty || is_empty)
                }),
            Self::Repeat(inner, min, _, _) => {
                let (first, can_be_empty) = inner.first();
                (first, can_be_empty || *min == 0)
            }
            Self::Reference(..) | Self::Captured(..) | Self::Call(_) => {
                (FirstCharacters::ANY, true)
            }
        }
    }

    /// Whether it means the same wherever in a line the match has begun.
    fn ignores_start(&self) -> bool {
        match self {
            Self::Empty
            | Self::Character(..)
            | Self::Set(_)
            | Self::LineEnd
            | Self::Reference(..) => true,
            Self::LineStart
            | Self::SearchStart
            | Self::WordBoundary(_)
            | Self::Captured(..)
            | Self::Call(_) => false,
            Self::Group(_, inner) | Self::Atomic(inner) | Self::Repeat(inner, ..) => {
                inner.ignores_start()
            }
            Self::Sequence(nodes) | Self::Choice(nodes) => nodes.iter().all(Self::ignores_start),
            Self::Look { behind, inner, .. } => !behind && inner.ignores_start(),
        }
    }

    /// Whether it begins with `.*` or the like and so looks for the rest of the
    /// pattern in the whole line.
    fn searches_line(&self) -> bool {
        let Self::Sequence(nodes) = self else {
            return false;
        };
        let is_search = matches!(
            nodes.first(),
            Some(Self::Repeat(inner, _, None, _)) if matches!(&**inner, Self::Set(set) if set.has_all())
        );
        is_search && nodes.iter().all(Self::ignores_start)
    }

    /// The least and most bytes that a match has, if there is a most.
    fn width(&self) -> (usize, Option<usize>) {
        match self {
            Self::Empty
            | Self::LineStart
            | Self::LineEnd
            | Self::SearchStart
            | Self::WordBoundary(_)
            | Self::Look { .. } => (0, Some(0)),
            Self::Character(..) | Self::Set(_) => (1, Some(4)),
            Self::Group(_, inner) | Self::Atomic(inner) => inner.width(),
            Self::Sequence(nodes) => nodes.iter().map(Self::width).fold(
                (0, Some(0)),
                |(least, most): (usize, Option<usize>), (min, max)| {
                    let most = most.zip(max).and_then(|(most, max)| most.checked_add(max));
                    (least.saturating_add(min), most)
                },
            ),
            Self::Choice(branches) => branches.iter().map(Self::width).fold(
                (usize::MAX, Some(0)),
                |(least, most), (min, max)| {
                    (
                        least.min(min),
                        most.zip(max).map(|(most, max)| most.max(max)),
                    )
                },
            ),
            Self::Repeat(inner, low, high, _) => {
                let (min, max) = inner.width();
                let most = max
                    .zip(*high)
                    .and_then(|(max, high)| max.checked_mul(high as usize));
                (min.saturating_mul(*low as usize), most)
            }
            Self::Reference(..) | Self::Captured(..) | Self::Call(_) => (0, None),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Operation {
    Character(char),
    /// The character in lower case.
    AnyCase(char),
    Set(usize),
    LineStart,
    LineEnd,
    SearchStart,
    WordBoundary(bool),
    Save(usize),
    /// The end of a group, where a call of the group returns.
    GroupEnd(usize),
    /// Go on at the first place, and at the second if that fails.
    Fork(usize, usize),
    Jump(usize),
    RepeatSet {
        set: usize,
        min: u32,
        max: u32,
        greed: Greed,
    },
    /// Note in a slot that no round of a loop has matched yet.
    LoopEntry(usize),
    LoopStart(usize),
    /// Go back for another round. One that matched nothing ends the loop if it is
    /// the first or `ends_empty` is set. Otherwise it has failed, so that another
    /// branch of it is tried.
    LoopEnd {
        slot: usize,
        /// The slot of `LoopEntry`.
        entry: usize,
        start: usize,
        ends_empty: bool,
    },
    /// What follows is matched on its own and ends in `Done`; `next` is after it.
    Look {
        negative: bool,
        next: usize,
    },
    LookBehind {
        negative: bool,
        min: usize,
        max: usize,
        next: usize,
    },
    Atomic {
        next: usize,
    },
    Done,
    Reference(usize, bool),
    Captured(usize, bool),
    Call(usize),
    End,
}

struct Compiler {
    operations: Vec<Operation>,
    sets: Vec<Set>,
    slots: usize,
}

impl Compiler {
    /// Add an operation and return its place.
    fn add(&mut self, operation: Operation) -> Option<usize> {
        if self.operations.len() >= MAX_OPERATIONS {
            return None;
        }
        self.operations.push(operation);
        Some(self.operations.len() - 1)
    }

    fn add_set(&mut self, set: Set) -> usize {
        self.sets.push(set);
        self.sets.len() - 1
    }

    fn node(&mut self, node: &Node) -> Option<()> {
        match node {
            Node::Empty => {}
            Node::Character(character, false) => {
                self.add(Operation::Character(*character))?;
            }
            Node::Character(character, true) => {
                self.add(Operation::AnyCase(lowercase(*character)))?;
            }
            Node::Set(set) => {
                let set = self.add_set(set.clone());
                self.add(Operation::Set(set))?;
            }
            Node::LineStart => {
                self.add(Operation::LineStart)?;
            }
            Node::LineEnd => {
                self.add(Operation::LineEnd)?;
            }
            Node::SearchStart => {
                self.add(Operation::SearchStart)?;
            }
            Node::WordBoundary(wanted) => {
                self.add(Operation::WordBoundary(*wanted))?;
            }
            Node::Group(group, inner) => {
                self.add(Operation::Save(group * 2))?;
                self.node(inner)?;
                self.add(Operation::GroupEnd(*group))?;
            }
            Node::Sequence(nodes) => {
                for node in nodes {
                    self.node(node)?;
                }
            }
            Node::Choice(branches) => {
                let mut jumps = Vec::new();
                for (index, branch) in branches.iter().enumerate() {
                    if index + 1 == branches.len() {
                        self.node(branch)?;
                        break;
                    }
                    let fork = self.add(Operation::Fork(0, 0))?;
                    self.node(branch)?;
                    jumps.push(self.add(Operation::Jump(0))?);
                    self.operations[fork] = Operation::Fork(fork + 1, self.operations.len());
                }
                for jump in jumps {
                    self.operations[jump] = Operation::Jump(self.operations.len());
                }
            }
            Node::Repeat(inner, min, max, greed) => self.repeat(inner, *min, *max, *greed)?,
            Node::Look {
                behind,
                negative,
                inner,
            } => {
                let look = self.add(Operation::Done)?;
                self.node(inner)?;
                self.add(Operation::Done)?;
                let next = self.operations.len();
                let (min, max) = inner.width();
                self.operations[look] = if *behind {
                    Operation::LookBehind {
                        negative: *negative,
                        min,
                        max: max.unwrap_or(usize::MAX),
                        next,
                    }
                } else {
                    Operation::Look {
                        negative: *negative,
                        next,
                    }
                };
            }
            Node::Atomic(inner) => self.atomic(|compiler| compiler.node(inner))?,
            Node::Reference(group, ignore_case) => {
                self.add(Operation::Reference(*group, *ignore_case))?;
            }
            Node::Captured(group, ignore_case) => {
                self.add(Operation::Captured(*group, *ignore_case))?;
            }
            Node::Call(group) => {
                self.add(Operation::Call(*group))?;
            }
        }
        Some(())
    }

    fn atomic(&mut self, inner: impl FnOnce(&mut Self) -> Option<()>) -> Option<()> {
        let start = self.add(Operation::Done)?;
        inner(self)?;
        self.add(Operation::Done)?;
        self.operations[start] = Operation::Atomic {
            next: self.operations.len(),
        };
        Some(())
    }

    fn repeat(&mut self, inner: &Node, min: u32, max: Option<u32>, greed: Greed) -> Option<()> {
        let set = match inner {
            Node::Set(set) => Some(set.clone()),
            Node::Character(character, ignore_case) => Some(Set::new(
                vec![Member::Range(*character, *character)],
                false,
                *ignore_case,
            )),
            _ => None,
        };
        if let Some(set) = set {
            let set = self.add_set(set);
            self.add(Operation::RepeatSet {
                set,
                min,
                max: max.unwrap_or(u32::MAX),
                greed,
            })?;
            return Some(());
        }
        if greed == Greed::Possessive {
            return self.atomic(|compiler| compiler.repeat(inner, min, max, Greed::Greedy));
        }
        // The first round of `+` belongs to its loop, those of `{2,}` do not.
        let has_first = max.is_none() && min == 1;
        let copies = if has_first { 0 } else { min };
        for _ in 0..copies {
            self.node(inner)?;
        }
        let fork = |body, end| match greed {
            Greed::Lazy => Operation::Fork(end, body),
            _ => Operation::Fork(body, end),
        };
        let Some(max) = max else {
            let slot = self.slots;
            let entry = slot + 1;
            self.slots += 2;
            self.add(Operation::LoopEntry(entry))?;
            if has_first {
                self.add(Operation::Jump(self.operations.len() + 2))?;
            }
            let start = self.add(Operation::Fork(0, 0))?;
            self.add(Operation::LoopStart(slot))?;
            self.node(inner)?;
            self.add(Operation::LoopEnd {
                slot,
                entry,
                start,
                ends_empty: matches!(inner, Node::Group(..)),
            })?;
            self.operations[start] = fork(start + 1, self.operations.len());
            return Some(());
        };
        let mut forks = Vec::new();
        for _ in min..max {
            forks.push(self.add(Operation::Fork(0, 0))?);
            self.node(inner)?;
        }
        for start in forks {
            self.operations[start] = fork(start + 1, self.operations.len());
        }
        Some(())
    }
}

/// A group that is matched again by a call.
#[derive(Clone, Debug)]
struct Frame {
    group: usize,
    /// Where in the text it begins.
    start: usize,
    /// Where the match goes on after it.
    back: usize,
    caller: usize,
    /// The loops of the caller.
    loops: Vec<usize>,
}

const NO_FRAME: usize = usize::MAX;

/// What the slot of `LoopEntry` holds before a round has matched.
const NO_ROUND: usize = usize::MAX;

#[derive(Clone, Copy, Debug)]
struct State {
    place: usize,
    position: usize,
    frame: usize,
}

/// What to do when a match fails, the last first.
#[derive(Clone, Copy, Debug)]
enum Undo {
    Slot(usize, usize),
    Continue(State),
    /// Give back characters of a set, down to a position.
    Fewer(State, usize),
    /// Take one more character of a set, so many times.
    More(State, usize, u32),
}

struct Machine<'t> {
    pattern: &'t Pattern,
    text: &'t str,
    captures: &'t [Option<String>],
    slots: Vec<usize>,
    undo: Vec<Undo>,
    frames: Vec<Frame>,
    active: usize,
    steps: usize,
    most_steps: usize,
}

impl Pattern {
    /// Read a pattern. With `minimal`, quantifiers are lazy unless a `?`
    /// follows them; with `is_dynamic`, `%1` stands for captured text. `None`
    /// means that Pandoc does not accept the pattern.
    pub(super) fn new(
        pattern: &str,
        ignore_case: bool,
        minimal: bool,
        is_dynamic: bool,
    ) -> Option<Self> {
        let mut parser = Parser {
            rest: pattern.chars(),
            flags: Flags {
                ignore_case,
                swap_greed: minimal,
            },
            groups: 0,
            depth: 0,
            is_dynamic,
        };
        let node = parser.choice(false)?;
        if parser.peek().is_some() {
            return None;
        }
        let groups = parser.groups + 1;
        let mut compiler = Compiler {
            operations: Vec::new(),
            sets: Vec::new(),
            slots: groups * 2,
        };
        compiler.node(&node)?;
        compiler.add(Operation::End)?;
        Some(Self {
            operations: compiler.operations,
            sets: compiler.sets,
            slots: compiler.slots,
            groups,
            first: node.first().0,
            searches_line: node.searches_line(),
            needs: if pattern.starts_with('^') {
                Some(Need::LineStart)
            } else {
                pattern.starts_with("\\b").then_some(Need::WordBoundary)
            },
        })
    }

    pub(super) fn first_characters(&self) -> FirstCharacters {
        self.first
    }

    /// Whether a pattern that matches nothing at one position of a line, not even
    /// an empty text, matches nothing at any later one.
    pub(super) fn searches_line(&self) -> bool {
        self.searches_line
    }

    /// Match at the start of `text`, which `previous` precedes in its line. The
    /// caller has to take an empty match for none. The steps that it took are added to
    /// `steps`, which `most_steps` limits.
    pub(super) fn match_start(
        &self,
        text: &str,
        previous: Option<char>,
        captures: &[Option<String>],
        steps: &mut usize,
        most_steps: usize,
    ) -> Result<Option<Found>, TooLong> {
        let is_allowed = match self.needs {
            None => true,
            Some(Need::LineStart) => previous.is_none(),
            Some(Need::WordBoundary) => {
                previous.is_some_and(is_word) != text.chars().next().is_some_and(is_word)
            }
        };
        if !is_allowed {
            return Ok(None);
        }
        let mut machine = Machine {
            pattern: self,
            text,
            captures,
            slots: vec![UNSET; self.slots],
            undo: Vec::new(),
            frames: Vec::new(),
            active: 0,
            steps: *steps,
            most_steps,
        };
        let start = State {
            place: 0,
            position: 0,
            frame: NO_FRAME,
        };
        let end = machine.run(start, None);
        *steps = machine.steps;
        let Some(length) = end? else {
            return Ok(None);
        };
        let groups = (0..self.groups)
            .map(|group| match group {
                0 => Some((0, length)),
                group => machine.group(group),
            })
            .collect();
        Ok(Some(Found { length, groups }))
    }
}

impl Machine<'_> {
    fn group(&self, group: usize) -> Option<(usize, usize)> {
        if group == 0 || group >= self.pattern.groups {
            return None;
        }
        let (start, end) = (self.slots[group * 2], self.slots[group * 2 + 1]);
        (end != UNSET && start <= end).then_some((start, end))
    }

    fn set_slot(&mut self, slot: usize, value: usize) {
        let old = std::mem::replace(&mut self.slots[slot], value);
        self.undo.push(Undo::Slot(slot, old));
    }

    fn character(&self, position: usize) -> Option<char> {
        match self.text.as_bytes().get(position)? {
            byte if byte.is_ascii() => Some(char::from(*byte)),
            _ => self.text[position..].chars().next(),
        }
    }

    fn previous(&self, position: usize) -> Option<char> {
        self.text[..position].chars().next_back()
    }

    /// Return to the last alternative above `base`, if there is one.
    fn back(&mut self, base: usize) -> Option<State> {
        while self.undo.len() > base {
            match self.undo.pop()? {
                Undo::Slot(slot, old) => self.slots[slot] = old,
                Undo::Continue(state) => return Some(state),
                Undo::Fewer(mut state, least) => {
                    let shorter = self.previous(state.position).map_or(1, char::len_utf8);
                    state.position -= shorter;
                    if state.position > least {
                        self.undo.push(Undo::Fewer(state, least));
                    }
                    return Some(state);
                }
                Undo::More(mut state, set, left) => {
                    let Some(next) = self
                        .character(state.position)
                        .filter(|next| self.pattern.sets[set].contains(*next))
                    else {
                        continue;
                    };
                    state.position += next.len_utf8();
                    if left > 1 {
                        self.undo.push(Undo::More(state, set, left - 1));
                    }
                    return Some(state);
                }
            }
        }
        None
    }

    /// Forget the alternatives above `base`, but not what the groups were.
    fn keep(&mut self, base: usize) {
        let mut end = base;
        for index in base..self.undo.len() {
            if matches!(self.undo[index], Undo::Slot(..)) {
                self.undo.swap(end, index);
                end += 1;
            }
        }
        self.undo.truncate(end);
    }

    fn undo_all(&mut self, base: usize) {
        while self.undo.len() > base {
            if let Some(Undo::Slot(slot, old)) = self.undo.pop() {
                self.slots[slot] = old;
            }
        }
    }

    /// Match what stands on its own, with a result that is final.
    fn run_inner(&mut self, start: State, end: Option<usize>) -> Result<Option<usize>, TooLong> {
        if self.active >= MAX_ACTIVE {
            return Err(TooLong);
        }
        self.active += 1;
        let result = self.run(start, end);
        self.active -= 1;
        result
    }

    /// Whether text that ends at the position matches. It begins at the start
    /// of what the look-behind can see or later.
    fn looks_behind(&mut self, state: State, min: usize, max: usize) -> Result<bool, TooLong> {
        let base = self.undo.len();
        let first = state.position.saturating_sub(max);
        for start in (first..=state.position.saturating_sub(min)).rev() {
            if !self.text.is_char_boundary(start) || state.position - start < min {
                continue;
            }
            let start = State {
                position: start,
                place: state.place + 1,
                ..state
            };
            let found = self.run_inner(start, Some(state.position))?;
            self.undo_all(base);
            if found.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Run from a place to the end of the pattern or of its part, and return
    /// where the match ends. With `end`, it must end there.
    fn run(&mut self, mut state: State, end: Option<usize>) -> Result<Option<usize>, TooLong> {
        let base = self.undo.len();
        let pattern = self.pattern;
        loop {
            self.steps += 1;
            if self.steps > self.most_steps || self.undo.len() > MAX_ALTERNATIVES {
                return Err(TooLong);
            }
            let State {
                place, position, ..
            } = state;
            state.place += 1;
            let holds = match pattern.operations[place] {
                Operation::Character(wanted) => {
                    let holds = self.character(position) == Some(wanted);
                    state.position += wanted.len_utf8();
                    holds
                }
                Operation::AnyCase(wanted) => match self.character(position) {
                    Some(found) if lowercase(found) == wanted => {
                        state.position += found.len_utf8();
                        true
                    }
                    _ => false,
                },
                Operation::Set(set) => match self.character(position) {
                    Some(found) if pattern.sets[set].contains(found) => {
                        state.position += found.len_utf8();
                        true
                    }
                    _ => false,
                },
                Operation::LineEnd => position == self.text.len(),
                Operation::LineStart | Operation::SearchStart => position == 0,
                Operation::WordBoundary(wanted) => {
                    // Both ends of the text count as one.
                    let is_boundary = match (self.previous(position), self.character(position)) {
                        (Some(before), Some(after)) => is_word(before) != is_word(after),
                        _ => true,
                    };
                    is_boundary == wanted
                }
                Operation::Save(slot) => {
                    self.set_slot(slot, position);
                    true
                }
                Operation::GroupEnd(group) => {
                    if !self.return_from(group, &mut state) {
                        self.set_slot(group * 2 + 1, position);
                    }
                    true
                }
                Operation::Fork(first, second) => {
                    self.undo.push(Undo::Continue(State {
                        place: second,
                        ..state
                    }));
                    state.place = first;
                    true
                }
                Operation::Jump(next) => {
                    state.place = next;
                    true
                }
                Operation::RepeatSet {
                    set,
                    min,
                    max,
                    greed,
                } => self.repeat_set(&mut state, set, min, max, greed),
                Operation::LoopStart(slot) => {
                    self.set_slot(slot, position);
                    true
                }
                Operation::LoopEntry(slot) => {
                    self.set_slot(slot, NO_ROUND);
                    true
                }
                Operation::LoopEnd {
                    slot,
                    entry,
                    start,
                    ends_empty,
                } => {
                    if self.slots[slot] == position {
                        ends_empty || self.slots[entry] == NO_ROUND
                    } else {
                        self.set_slot(entry, position);
                        state.place = start;
                        true
                    }
                }
                Operation::Look { negative, next } => {
                    let mark = self.undo.len();
                    let found = self.run_inner(state, None)?.is_some();
                    if found && !negative {
                        self.keep(mark);
                    } else {
                        self.undo_all(mark);
                    }
                    state.place = next;
                    found != negative
                }
                Operation::LookBehind {
                    negative,
                    min,
                    max,
                    next,
                } => {
                    let found = self.looks_behind(State { place, ..state }, min, max)?;
                    state.place = next;
                    found != negative
                }
                Operation::Atomic { next } => {
                    let mark = self.undo.len();
                    let found = self.run_inner(state, None)?;
                    self.keep(mark);
                    state.place = next;
                    if let Some(end) = found {
                        state.position = end;
                    }
                    found.is_some()
                }
                Operation::Reference(group, ignore_case) => {
                    self.repeat_group(&mut state, group, ignore_case)
                }
                Operation::Captured(group, ignore_case) => {
                    let captures = self.captures;
                    match captures.get(group).filter(|_| group > 0) {
                        Some(Some(wanted)) => self.repeat_text(&mut state, wanted, ignore_case),
                        _ => false,
                    }
                }
                Operation::Call(group) => self.call(&mut state, group),
                Operation::Done => {
                    if end.is_none_or(|end| end == position) {
                        return Ok(Some(position));
                    }
                    false
                }
                Operation::End => {
                    if !self.return_from(0, &mut state) {
                        return Ok(Some(position));
                    }
                    true
                }
            };
            if !holds {
                match self.back(base) {
                    Some(earlier) => state = earlier,
                    None => return Ok(None),
                }
            }
        }
    }

    fn repeat_set(
        &mut self,
        state: &mut State,
        set: usize,
        min: u32,
        max: u32,
        greed: Greed,
    ) -> bool {
        let set_index = set;
        let set = &self.pattern.sets[set];
        let start = state.position;
        let most = if greed == Greed::Lazy { min } else { max };
        let mut position = start;
        let mut least = start;
        let mut count = 0;
        while count < most {
            match self.character(position) {
                Some(next) if set.contains(next) => position += next.len_utf8(),
                _ => break,
            }
            count += 1;
            if count == min {
                least = position;
            }
        }
        self.steps += (position - start) / BYTES_PER_STEP;
        if count < min {
            return false;
        }
        state.position = position;
        match greed {
            Greed::Greedy if position > least => self.undo.push(Undo::Fewer(*state, least)),
            Greed::Lazy if max > min => {
                self.undo.push(Undo::More(*state, set_index, max - min));
            }
            _ => {}
        }
        true
    }

    /// Match the text of a group again.
    fn repeat_group(&mut self, state: &mut State, group: usize, ignore_case: bool) -> bool {
        let Some((start, end)) = self.group(group) else {
            return false;
        };
        let text = self.text;
        self.repeat_text(state, &text[start..end], ignore_case)
    }

    fn repeat_text(&mut self, state: &mut State, wanted: &str, ignore_case: bool) -> bool {
        match super::prefix_length(&self.text[state.position..], wanted, ignore_case) {
            Some(length) => {
                self.steps += length / BYTES_PER_STEP;
                state.position += length;
                true
            }
            None => false,
        }
    }

    fn call(&mut self, state: &mut State, group: usize) -> bool {
        let start = match group {
            0 => Some(0),
            group => self
                .pattern
                .operations
                .iter()
                .position(
                    |operation| matches!(operation, Operation::Save(slot) if *slot == group * 2),
                )
                .map(|save| save + 1),
        };
        let Some(start) = start else {
            return false;
        };
        // A call within itself that has read nothing would never end.
        let mut caller = self.frames.get(state.frame);
        while let Some(frame) = caller.filter(|frame| frame.start == state.position) {
            self.steps += 1;
            if frame.group == group {
                return false;
            }
            caller = self.frames.get(frame.caller);
        }
        if group == 0 && state.position == 0 {
            return false;
        }
        let loops = self.slots[self.pattern.groups * 2..].to_vec();
        self.steps += loops.len();
        self.frames.push(Frame {
            group,
            start: state.position,
            back: state.place,
            caller: state.frame,
            loops,
        });
        state.frame = self.frames.len() - 1;
        state.place = start;
        true
    }

    /// Go back to the caller if the end of `group` is the end of a call.
    fn return_from(&mut self, group: usize, state: &mut State) -> bool {
        let Some(frame) = self.frames.get(state.frame) else {
            return false;
        };
        if frame.group != group {
            return false;
        }
        let frame = frame.clone();
        for (index, value) in frame.loops.iter().enumerate() {
            self.set_slot(self.pattern.groups * 2 + index, *value);
        }
        state.place = frame.back;
        state.frame = frame.caller;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Pattern, TooLong};

    fn found(pattern: &str, text: &str) -> Option<String> {
        found_after(pattern, None, text)
    }

    fn found_after(pattern: &str, previous: Option<char>, text: &str) -> Option<String> {
        let pattern = Pattern::new(pattern, false, false, false).expect(pattern);
        let found = pattern
            .match_start(text, previous, &[], &mut 0, 1_000_000)
            .unwrap()
            .filter(|found| found.length > 0)?;
        Some(text[..found.length].to_owned())
    }

    // The expected results are those of Pandoc 3.14.
    #[test]
    fn patterns_match_as_in_pandoc() {
        for (pattern, text, expected) in [
            ("a++b", "aab", Some("aab")),
            ("a*+a", "aaa", None),
            ("(?:a|ab)++c", "abc", None),
            ("a{,3}", "aaaa", Some("aaa")),
            ("a{,}b", "a{,}b", Some("a{,}b")),
            ("(?|a(b)|c(d))\\1", "cdd", Some("cdd")),
            ("(?|(a)|(b)(c))(d)\\3", "bcdd", Some("bcdd")),
            ("\\((?:[^()]|(?R))*\\)", "(a(b)c)(d", Some("(a(b)c)")),
            ("(\\((?:[^()]|(?1))*\\))", "(a(b)c)(d", Some("(a(b)c)")),
            ("(a|ab)(?1)c", "aabc", Some("aabc")),
            ("((a|b))(?1)\\2", "aba", None),
            ("((a|b))(?1)\\2", "abb", Some("abb")),
            ("(a|b)(?1)\\1", "aba", Some("aba")),
            ("(?=(a+))\\1a", "aa", None),
            ("(?:a??)*b", "aab", Some("aab")),
            ("(?:|a)+b", "aab", Some("aab")),
            ("(?:[^\"-]*+|-.)*+\"", "a-\"\"", Some("a-\"\"")),
            ("(?>(a+))\\1", "aaa", None),
            ("a(?i)b", "aB", Some("aB")),
            ("(?:a(?i)b|c)d", "Cd", Some("Cd")),
            ("(?:a(?i)b|c)d", "aBD", None),
            ("(?U)-a.*b", "-ab-b", Some("-ab")),
            ("[a-\\d]+", "a-1b", Some("a-1")),
            ("[]a]+", "a]b", Some("a]")),
            ("[\\300-\\326]", "\u{c0}", Some("\u{c0}")),
            ("[[:^alpha:]]+", "-1a", Some("-1")),
            ("[\\Q+-9]\\E]+", "9-]+5", Some("9-]+")),
            ("[a-\\Qc\\E]+", "a-cb", Some("a-c")),
            ("[\\Qa\\E-c]+", "a-cb", Some("a-c")),
            ("[\\Q\\E]", "\\", None),
            ("\\w+", "a\u{e9}_9-", Some("a\u{e9}_9")),
            ("\\w+", "e\u{301}x", Some("e")),
            ("\\d+", "12\u{663}", Some("12")),
            ("(a)|b\\1", "b", None),
            ("(?R)a", "a", None),
            ("(?R)?a", "aaa", Some("a")),
            ("(a?(?1))a", "a", None),
            ("()a", "a", Some("a")),
            ("b*", "a", None),
        ] {
            assert_eq!(
                found(pattern, text).as_deref(),
                expected,
                "{pattern} {text}"
            );
        }
    }

    #[test]
    fn a_pattern_does_not_see_what_precedes_the_match() {
        assert_eq!(found_after("(?<=-)b", Some('-'), "b"), None);
        assert_eq!(found_after("(?<!-)b", Some('-'), "b"), Some("b".into()));
        assert_eq!(found_after("(?<=^)b", Some('-'), "b"), Some("b".into()));
        assert_eq!(found_after("(?<=\\b)b", Some('_'), "b"), Some("b".into()));
        assert_eq!(found_after("^b", Some('-'), "b"), None);
        assert_eq!(found_after("(^b)", Some('-'), "b"), Some("b".into()));
        assert_eq!(found_after("^x|b", Some('-'), "b"), None);
        assert_eq!(found_after("\\bb", Some('_'), "b"), None);
        assert_eq!(found_after("(\\bb)", Some('_'), "b"), Some("b".into()));
        assert_eq!(found_after("\\b-", Some('b'), "-"), Some("-".into()));
        assert_eq!(found_after("\\b-", None, "-"), None);
        assert_eq!(found("-\\b", "-"), Some("-".into()));
        assert_eq!(found("\\B-", "-"), None);
        assert_eq!(found("\\w+(?<!ab)c", "abc"), None);
        assert_eq!(found("x*(?<=x*)y", "xxy"), Some("xxy".into()));
        assert_eq!(found("-a(?<=a$)-", "-a-"), None);
        assert_eq!(found("-a(?<=a(?=-))-", "-a-"), Some("-a-".into()));
    }

    #[test]
    fn patterns_that_pandoc_refuses_are_refused() {
        for pattern in [
            "{2}",
            "*a",
            "(*a)",
            "a**",
            "a+++",
            "a{2}{3}",
            "a{3,1}",
            "^*a",
            "\\b*a",
            "(a",
            "a)",
            "a\\",
            "[a",
            "[]",
            "\\y",
            "\\e",
            "\\Z",
            "\\Qa\\E",
            "\\x4",
            "\\x{110000}",
            "\\\u{e9}",
            "(?<n>a)",
            "(?P<n>a)",
            "(?#c)a",
            "(?x)a",
            "(?(1)a|b)",
            "(a)\\k1",
            "(a)\\g{-1}",
            "[\\e]",
            "[\\Q]",
            "[a\\Eb]",
        ] {
            assert!(
                Pattern::new(pattern, false, false, false).is_none(),
                "{pattern}"
            );
        }
        let nested = "(".repeat(10_000) + &")".repeat(10_000);
        assert!(Pattern::new(&nested, false, false, false).is_none());
        assert!(Pattern::new("(?:(?:(?:ab){99}){99}){99}", false, false, false).is_none());
    }

    // Expected lengths were observed with pinned Pandoc 3.14.
    #[test]
    fn a_round_that_matches_nothing_ends_or_fails_as_in_the_reference() {
        let texts = ["c", "ac", "bc", "abc", "bac", "aac", "bbc", "abac", "aabbc"];
        for (pattern, found) in [
            ("(?:a?|b)*+c", "110101011"),
            ("(?:a?|b)++c", "110101011"),
            ("(?>(?:a?|b)+)c", "110101011"),
            ("(a*|b)*+c", "110001000"),
            ("(?:a?|b){2,}+c", "110001000"),
            ("(?:|b)*+c", "100000000"),
            ("(?:a?|b)*c", "111111111"),
            ("(?:a?|b|c)*", "010101011"),
            ("(a?|b|c)*", "000000000"),
            ("(?:a?b?|c)*+", "011111111"),
        ] {
            let compiled = Pattern::new(pattern, false, false, false).unwrap();
            let is_whole = |text: &&str| {
                let result = compiled.match_start(text, None, &[], &mut 0, 10_000);
                let length = result.unwrap().map_or(0, |found| found.length);
                if length == text.len() { '1' } else { '0' }
            };
            let whole = texts.iter().map(is_whole).collect::<String>();
            assert_eq!(whole, found, "{pattern}");
        }
    }

    #[test]
    fn a_pattern_that_searches_the_line_fails_from_there_on() {
        for (pattern, searches) in [
            (".*?(?=x|\\.$)", true),
            (".*x", true),
            (".+?(a)\\1(?!b)", true),
            ("(?:.*x)", true),
            (".*x|y", false),
            (".{0,3}x", false),
            ("[^b]*x", false),
            (".*\\bx", false),
            (".*(?<=a)x", false),
            (".*?(?:^|b)x", false),
            (".*?(?R)?x", false),
        ] {
            let compiled = Pattern::new(pattern, false, false, false).unwrap();
            assert_eq!(compiled.searches_line(), searches, "{pattern}");
            let texts = ["aab.", "aaxb", "xaab", "bxaa", "aabb", "", "x."];
            for text in texts.iter().filter(|_| searches) {
                let mut has_failed = false;
                for start in 0..=text.len() {
                    let found = compiled.match_start(&text[start..], None, &[], &mut 0, 10_000);
                    let is_found = found.unwrap().is_some();
                    assert!(!(has_failed && is_found), "{pattern} {text} {start}");
                    has_failed = !is_found;
                }
            }
        }
    }

    #[test]
    fn a_search_ends_at_its_limit() {
        for (pattern, text) in [
            ("(?:a|a)*b", "a".repeat(200)),
            ("(a*)*b", "a".repeat(200)),
            ("(?:a?){60}a{60}b", "a".repeat(60)),
        ] {
            let pattern = Pattern::new(pattern, false, false, false).unwrap();
            let mut steps = 0;
            let result = pattern.match_start(&text, None, &[], &mut steps, 100_000);
            assert_eq!(result, Err(TooLong));
            assert!(steps <= 100_001);
        }
    }
}
