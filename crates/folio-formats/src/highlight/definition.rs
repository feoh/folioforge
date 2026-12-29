//! Syntax definitions in the XML format of KDE's KSyntaxHighlighting, which
//! `--syntax-definition` names: contexts with rules that turn text into
//! tokens and move to other contexts.

use super::{MAX_CODE_TOKENS, MAX_LINE_BYTES, Token, TokenKind};
use crate::xml_tree::{self, Content, Element};
use fancy_regex::{Regex, RegexBuilder};
use folio_core::model::ValidationLimits;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_DEFINITION_BYTES: usize = 1024 * 1024;
/// Text of a definition with its entities in place.
const MAX_EXPANDED_BYTES: usize = 4 * 1024 * 1024;
const MAX_ENTITY_DEPTH: usize = 16;
/// Entities put in place, which counts those that are empty.
const MAX_ENTITIES: usize = 200_000;
const MAX_RULES: usize = 20_000;
const MAX_CONTEXT_DEPTH: usize = 256;
const MAX_INCLUDE_DEPTH: usize = 32;
const MAX_CODE_BYTES: usize = 512 * 1024;
/// Rules tried for one code block, over all its positions.
const MAX_STEPS: usize = 50_000_000;
/// Moves between contexts at one position before a character is taken.
const MAX_IDLE_MOVES: usize = 1_000;
const REGEX_BACKTRACK_LIMIT: usize = 100_000;
/// Memory for one pattern that is made while code is read.
const DYNAMIC_REGEX_BYTES: usize = 1024 * 1024;
const MAX_CACHED_REGEXES: usize = 256;
/// What it costs in steps to reach the limit above.
const REGEX_STEPS: usize = 100_000;
/// Making a pattern takes from microseconds to a tenth of a second. The time
/// counts this many times, so that at most a few seconds go into it.
const COMPILE_WEIGHT: u32 = 4;
/// How far a pattern looks is not known, so in longer lines the time it takes
/// counts, at this rate for a step.
const TIMED_LINE_BYTES: usize = 1024;
/// A build without optimization, as the tests use, is several times slower and
/// gets as much more time for the same work.
const STEP_TIME: Duration = Duration::from_nanos(if cfg!(debug_assertions) { 800 } else { 200 });

/// One language of a definition file.
#[derive(Clone, Debug)]
pub struct CustomSyntaxDefinition {
    language: Arc<Language>,
}

impl PartialEq for CustomSyntaxDefinition {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.language, &other.language)
    }
}

#[derive(Debug)]
struct Language {
    /// The name of the definition file, by which the language is known.
    short_name: String,
    name: String,
    /// File name extensions.
    extensions: Vec<String>,
    contexts: Vec<Context>,
    lists: HashMap<String, Words>,
    delimiters: Characters,
    ignores_keyword_case: bool,
}

/// The keywords of a list, and the same in lower case.
#[derive(Debug, Default)]
struct Words {
    exact: HashSet<String>,
    lowercase: HashSet<String>,
}

/// A set of characters in order.
#[derive(Clone, Debug)]
struct Characters(Vec<char>);

impl FromIterator<char> for Characters {
    fn from_iter<T: IntoIterator<Item = char>>(characters: T) -> Self {
        let mut characters = characters.into_iter().collect::<Vec<_>>();
        characters.sort_unstable();
        characters.dedup();
        Self(characters)
    }
}

impl Characters {
    fn contains(&self, character: char) -> bool {
        self.0.binary_search(&character).is_ok()
    }
}

#[derive(Debug)]
struct Context {
    kind: TokenKind,
    rules: Vec<Rule>,
    line_end: Vec<Move>,
    line_empty: Vec<Move>,
    fallthrough: Option<Vec<Move>>,
}

#[derive(Clone, Debug)]
struct Rule {
    matcher: Matcher,
    kind: TokenKind,
    moves: Vec<Move>,
    lookahead: bool,
    first_non_space: bool,
    column: Option<usize>,
    children: Vec<Rule>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Move {
    Pop,
    Push(usize),
    /// To a context that the definition does not have.
    Missing(Target),
}

/// Languages of Pandoc 3.14 that no class of a code block names in this way.
const MORE_LANGUAGES: [&str; 12] = [
    "Alerts",
    "Apache Configuration",
    "Debian Control",
    "GCCExtensions",
    "Intel x86 (NASM)",
    "MIPS Assembler",
    "PHP/PHP",
    "R documentation",
    "SPDX-Comments",
    "SQL (MySQL)",
    "SQL (PostgreSQL)",
    "x.org Configuration",
];

/// `context##language`; the language is empty for the definition's own.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Target {
    context: String,
    language: String,
}

impl Target {
    fn new(text: &str) -> Self {
        let (context, language) = text.split_once("##").unwrap_or((text, ""));
        Self {
            context: context.to_owned(),
            language: language.to_owned(),
        }
    }

    /// Whether the target is in a language that is known, but whose rules
    /// cannot be used here. Such a target counts as staying.
    fn is_elsewhere(&self, definitions: &[CustomSyntaxDefinition]) -> bool {
        let name = &self.language;
        !name.is_empty()
            && (super::reference_language(name).is_some()
                || super::short_name_language(name).is_some()
                || MORE_LANGUAGES.contains(&name.as_str())
                || (definitions.iter()).any(|definition| definition.language.name == *name))
    }
}

/// Why code has no tokens although a definition has its language.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CustomSyntaxError {
    /// The definition is wrong in a rule that the code needs. Pandoc leaves
    /// such code plain and warns.
    Definition(String),
    Limit(String),
}

#[derive(Clone, Debug)]
enum Matcher {
    Char(char),
    TwoChars(char, char),
    AnyChar(Characters),
    String {
        text: String,
        ignore_case: bool,
        word: bool,
    },
    /// A pattern that refers to what the context was entered with.
    DynamicString(String),
    DynamicChar(usize),
    DynamicRegex {
        pattern: String,
        ignore_case: bool,
        minimal: bool,
    },
    Regex(Arc<Pattern>),
    /// A pattern that cannot be compiled.
    BrokenRegex(String),
    MissingRules(Target),
    Keyword {
        list: String,
        ignore_case: Option<bool>,
    },
    Int,
    Float,
    Octal,
    Hexadecimal,
    CharEscape,
    CharLiteral,
    Range(char, char),
    LineContinue(char),
    Spaces,
    Identifier,
}

impl CustomSyntaxDefinition {
    /// The language's name for a class that is this name or the extension of its
    /// files, alone or at the end of a file name.
    pub(crate) fn name_for_class(&self, class: &str) -> Option<String> {
        let name = &self.language.name;
        if name.to_lowercase() == class.to_lowercase() {
            return Some(class.to_owned());
        }
        let file_name = class.to_lowercase();
        let extension = file_name.rsplit('.').next()?;
        let is_known = self.language.extensions.iter().any(|own| own == extension);
        is_known.then(|| name.to_lowercase())
    }

    /// The name that marks code of the language in output.
    pub fn short_name(&self) -> &str {
        &self.language.short_name
    }
}

/// The first of the definitions that a class names.
pub fn find_custom_syntax<'a>(
    definitions: &'a [CustomSyntaxDefinition],
    class: &str,
) -> Option<&'a CustomSyntaxDefinition> {
    definitions.iter().find(|definition| {
        let language = &definition.language;
        language.short_name.eq_ignore_ascii_case(class)
            || language.name.to_lowercase() == class.to_lowercase()
            || language.extensions.iter().any(|known| known == class)
    })
}

/// Read a definition file named `short_name`, without its extension.
pub fn parse_custom_syntax(
    source: &str,
    short_name: &str,
) -> Result<CustomSyntaxDefinition, String> {
    let malformed = |error: String| format!("malformed syntax definition: {error}");
    if source.len() > MAX_DEFINITION_BYTES {
        return Err(format!(
            "syntax definition exceeds the {MAX_DEFINITION_BYTES} byte limit"
        ));
    }
    let source = expand_entities(source)?;
    let limits = ValidationLimits {
        max_nodes: 400_000,
        max_depth: 64,
    };
    let content = xml_tree::parse(&source, limits).map_err(malformed)?;
    let root = content
        .iter()
        .find_map(|item| match item {
            Content::Element(element) => Some(element),
            _ => None,
        })
        .filter(|root| root.name == "language")
        .ok_or("syntax definition root element must be language")?;
    Ok(CustomSyntaxDefinition {
        language: Arc::new(Language::read(root, short_name)?),
    })
}

/// Replace the entities that the document type declares. Definitions use them
/// for parts of patterns.
fn expand_entities(source: &str) -> Result<String, String> {
    let Some(start) = source.find("<!DOCTYPE") else {
        return Ok(source.to_owned());
    };
    let declaration = &source[start..];
    let bracket = declaration.find('[');
    let close = declaration.find('>').ok_or("unclosed document type")?;
    let (subset, length) = match bracket.filter(|bracket| *bracket < close) {
        Some(bracket) => {
            let end = declaration[bracket..]
                .find("]>")
                .map(|end| bracket + end)
                .or_else(|| {
                    let end = declaration[bracket..].find(']')? + bracket;
                    declaration[end + 1..]
                        .trim_start()
                        .starts_with('>')
                        .then_some(end)
                })
                .ok_or("unclosed document type")?;
            let after = declaration[end..].find('>').map_or(end, |at| end + at + 1);
            (&declaration[bracket + 1..end], after)
        }
        None => ("", close + 1),
    };
    let mut entities = HashMap::new();
    for entity in subset.split("<!ENTITY").skip(1) {
        let entity = entity.trim_start();
        let name_end = entity
            .find(char::is_whitespace)
            .ok_or("malformed entity declaration")?;
        let value = entity[name_end..].trim_start();
        let quote = value
            .chars()
            .next()
            .filter(|quote| matches!(quote, '"' | '\''))
            .ok_or("external entities are not supported in syntax definitions")?;
        let value = value[1..]
            .split(quote)
            .next()
            .ok_or("malformed entity declaration")?;
        entities.insert(&entity[..name_end], value);
    }
    let mut output = source[..start].to_owned();
    expand(&source[start + length..], &entities, 0, &mut 0, &mut output)?;
    Ok(output)
}

fn expand(
    text: &str,
    entities: &HashMap<&str, &str>,
    depth: usize,
    expanded: &mut usize,
    output: &mut String,
) -> Result<(), String> {
    if depth > MAX_ENTITY_DEPTH {
        return Err("syntax definition entities are nested too deeply".into());
    }
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        output.push_str(&rest[..start]);
        rest = &rest[start..];
        // A name ends where another reference or markup begins.
        let known = rest[1..]
            .find([';', '&', '<'])
            .map(|length| length + 1)
            .filter(|end| rest[*end..].starts_with(';'))
            .and_then(|end| Some((entities.get(&rest[1..end])?, end)));
        if let Some((value, end)) = known {
            *expanded += 1;
            expand(value, entities, depth + 1, expanded, output)?;
            rest = &rest[end + 1..];
        } else {
            output.push('&');
            rest = &rest[1..];
        }
        if output.len() > MAX_EXPANDED_BYTES || *expanded > MAX_ENTITIES {
            return Err("syntax definition entities expand to too much text".into());
        }
    }
    output.push_str(rest);
    Ok(())
}

fn is_true(value: &str) -> bool {
    matches!(value.to_ascii_lowercase().as_str(), "true" | "1" | "yes")
}

fn is_false(value: &str) -> bool {
    matches!(value.to_ascii_lowercase().as_str(), "false" | "0" | "no")
}

fn style_kind(style: &str) -> TokenKind {
    match style {
        "dsKeyword" => TokenKind::Keyword,
        "dsDataType" => TokenKind::Type,
        "dsDecVal" => TokenKind::Number,
        "dsBaseN" => TokenKind::BaseN,
        "dsFloat" => TokenKind::Float,
        "dsConstant" => TokenKind::Constant,
        "dsChar" => TokenKind::Character,
        "dsSpecialChar" => TokenKind::SpecialChar,
        "dsString" => TokenKind::String,
        "dsVerbatimString" => TokenKind::VerbatimString,
        "dsSpecialString" => TokenKind::SpecialString,
        "dsImport" => TokenKind::Import,
        "dsComment" => TokenKind::Comment,
        "dsDocumentation" => TokenKind::Documentation,
        "dsAnnotation" => TokenKind::Annotation,
        "dsCommentVar" => TokenKind::CommentVariable,
        "dsOthers" => TokenKind::Other,
        "dsFunction" => TokenKind::Function,
        "dsVariable" => TokenKind::Variable,
        "dsControlFlow" => TokenKind::ControlFlow,
        "dsOperator" => TokenKind::Operator,
        "dsBuiltIn" => TokenKind::BuiltIn,
        "dsExtension" => TokenKind::Extension,
        "dsPreprocessor" => TokenKind::Preprocessor,
        "dsAttribute" => TokenKind::Attribute,
        "dsRegionMarker" => TokenKind::RegionMarker,
        "dsInformation" => TokenKind::Information,
        "dsWarning" => TokenKind::Warning,
        "dsAlert" => TokenKind::Alert,
        "dsError" => TokenKind::Error,
        _ => TokenKind::Normal,
    }
}

const DELIMITERS: &str = " \n\t.():!+,-<=>%&*/;?[]^{|}~\\";

struct Reader<'a> {
    language: &'a str,
    contexts: HashMap<&'a str, usize>,
    elements: Vec<&'a Element>,
    kinds: HashMap<&'a str, TokenKind>,
    rules: usize,
}

impl Language {
    fn read(root: &Element, short_name: &str) -> Result<Self, String> {
        let name = root
            .attribute("name")
            .filter(|name| !name.is_empty())
            .ok_or("syntax definition requires a language name")?;
        let extensions = root
            .value("extensions")
            .split([';', ' '])
            .map(|extension| extension.trim_start_matches("*."))
            .filter(|extension| !extension.is_empty())
            .map(str::to_owned)
            .collect();
        let highlighting = root
            .child("highlighting")
            .ok_or("syntax definition requires a highlighting element")?;
        let elements = highlighting
            .child("contexts")
            .map(|contexts| contexts.named("context").collect::<Vec<_>>())
            .filter(|contexts| !contexts.is_empty())
            .ok_or("syntax definition requires a context")?;
        let kinds = highlighting
            .named("itemDatas")
            .flat_map(|items| items.named("itemData"))
            .map(|item| (item.value("name"), style_kind(item.value("defStyleNum"))))
            .collect();
        let mut reader = Reader {
            language: name,
            contexts: elements
                .iter()
                .enumerate()
                .map(|(index, context)| (context.value("name"), index))
                .collect(),
            elements,
            kinds,
            rules: 0,
        };
        let contexts = (0..reader.elements.len())
            .map(|index| reader.context(index))
            .collect::<Result<_, _>>()?;
        let lists = highlighting
            .named("list")
            .map(|list| {
                let mut words = Words::default();
                for item in list.named("item") {
                    let word = item.text().trim().to_owned();
                    words.lowercase.insert(word.to_lowercase());
                    words.exact.insert(word);
                }
                (list.value("name").to_owned(), words)
            })
            .collect();
        let keywords = root
            .child("general")
            .and_then(|general| general.child("keywords"));
        let setting = |name: &str| keywords.map_or("", |keywords| keywords.value(name));
        let weak = setting("weakDeliminator");
        let delimiters = DELIMITERS
            .chars()
            .filter(|delimiter| !weak.contains(*delimiter))
            .chain(setting("additionalDeliminator").chars())
            .collect();
        Ok(Self {
            short_name: short_name.to_owned(),
            name: name.to_owned(),
            extensions,
            contexts,
            lists,
            delimiters,
            ignores_keyword_case: is_false(setting("casesensitive")),
        })
    }

    fn is_delimiter(&self, character: Option<char>) -> bool {
        character.is_none_or(|character| {
            character.is_whitespace() || self.delimiters.contains(character)
        })
    }
}

impl Reader<'_> {
    fn context(&mut self, index: usize) -> Result<Context, String> {
        let element = self.elements[index];
        let own_kind = self.kind(element.value("attribute"));
        let mut rules = Vec::new();
        self.rules(element, own_kind, &mut vec![index], &mut rules)?;
        let line_end = self.moves(element.value("lineEndContext"));
        let line_empty = element
            .attribute("lineEmptyContext")
            .map_or_else(|| line_end.clone(), |moves| self.moves(moves));
        let falls_through = element
            .attribute("fallthroughContext")
            .filter(|target| !matches!(*target, "" | "#stay"))
            .filter(|_| !is_false(element.value("fallthrough")));
        Ok(Context {
            kind: own_kind,
            rules,
            line_end,
            line_empty,
            fallthrough: falls_through.map(|target| self.moves(target)),
        })
    }

    fn kind(&self, attribute: &str) -> TokenKind {
        self.kinds
            .get(attribute)
            .copied()
            .unwrap_or(TokenKind::Normal)
    }

    /// The context of a name, which can say `##` and the own language after it.
    /// The language alone stands for its first context.
    fn index(&self, name: &str) -> Option<usize> {
        match name.split_once("##") {
            Some(("", language)) if language == self.language => Some(0),
            Some((name, language)) if language == self.language => self.contexts.get(name).copied(),
            _ => self.contexts.get(name).copied(),
        }
    }

    /// `#pop#pop!Name`, `Name` or `#stay`.
    fn moves(&self, target: &str) -> Vec<Move> {
        let mut moves = Vec::new();
        let mut rest = target.trim();
        while let Some(tail) = rest.strip_prefix("#pop") {
            moves.push(Move::Pop);
            rest = tail.strip_prefix('!').unwrap_or(tail);
        }
        if let Some(index) = self.index(rest) {
            moves.push(Move::Push(index));
        } else if !matches!(rest, "" | "#stay") {
            moves.push(Move::Missing(Target::new(rest)));
        }
        moves
    }

    /// The rules in an element, with included ones in place.
    fn rules(
        &mut self,
        element: &Element,
        own_kind: TokenKind,
        including: &mut Vec<usize>,
        rules: &mut Vec<Rule>,
    ) -> Result<(), String> {
        for element in element.elements() {
            self.rules += 1;
            if self.rules > MAX_RULES {
                return Err("syntax definition has too many rules".into());
            }
            if element.name != "IncludeRules" {
                rules.push(self.rule(element, own_kind, including)?);
                continue;
            }
            let Some(index) = self.index(element.value("context")) else {
                rules.push(Rule {
                    matcher: Matcher::MissingRules(Target::new(element.value("context"))),
                    kind: own_kind,
                    moves: Vec::new(),
                    lookahead: false,
                    first_non_space: false,
                    column: None,
                    children: Vec::new(),
                });
                continue;
            };
            if including.contains(&index) || including.len() >= MAX_INCLUDE_DEPTH {
                continue;
            }
            including.push(index);
            let included = self.elements[index];
            let kind = self.kind(included.value("attribute"));
            self.rules(included, kind, including, rules)?;
            including.pop();
        }
        Ok(())
    }

    fn rule(
        &mut self,
        element: &Element,
        own_kind: TokenKind,
        including: &mut Vec<usize>,
    ) -> Result<Rule, String> {
        let mut children = Vec::new();
        self.rules(element, own_kind, including, &mut children)?;
        let character = |name: &str| element.value(name).chars().next().unwrap_or('\0');
        let ignore_case = element.attribute("insensitive").map(is_true);
        let dynamic = is_true(element.value("dynamic"));
        let text = element.value("String");
        let matcher = match element.name.as_str() {
            "DetectChar" => match character("char").to_digit(10) {
                Some(group) if dynamic => Matcher::DynamicChar(group as usize),
                _ => Matcher::Char(character("char")),
            },
            "Detect2Chars" => Matcher::TwoChars(character("char"), character("char1")),
            "AnyChar" => Matcher::AnyChar(text.chars().collect()),
            "StringDetect" if dynamic => Matcher::DynamicString(text.to_owned()),
            "StringDetect" | "WordDetect" => Matcher::String {
                text: text.to_owned(),
                ignore_case: ignore_case.unwrap_or(false),
                word: element.name == "WordDetect",
            },
            "RegExpr" => {
                let ignore_case = ignore_case.unwrap_or(false);
                let minimal = is_true(element.value("minimal"));
                if dynamic {
                    Matcher::DynamicRegex {
                        pattern: text.to_owned(),
                        ignore_case,
                        minimal,
                    }
                } else {
                    compile(text, ignore_case, minimal, None).map_or_else(
                        || Matcher::BrokenRegex(text.to_owned()),
                        |regex| Matcher::Regex(Arc::new(regex)),
                    )
                }
            }
            "keyword" => Matcher::Keyword {
                list: text.to_owned(),
                ignore_case,
            },
            "Int" => Matcher::Int,
            "Float" => Matcher::Float,
            "HlCOct" => Matcher::Octal,
            "HlCHex" => Matcher::Hexadecimal,
            "HlCStringChar" => Matcher::CharEscape,
            "HlCChar" => Matcher::CharLiteral,
            "RangeDetect" => Matcher::Range(character("char"), character("char1")),
            "LineContinue" => Matcher::LineContinue(
                element
                    .attribute("char")
                    .and_then(|text| text.chars().next())
                    .unwrap_or('\\'),
            ),
            "DetectSpaces" => Matcher::Spaces,
            "DetectIdentifier" => Matcher::Identifier,
            name => return Err(format!("unsupported syntax definition rule <{name}>")),
        };
        let attribute = element.value("attribute");
        Ok(Rule {
            matcher,
            kind: if attribute.is_empty() {
                own_kind
            } else {
                self.kind(attribute)
            },
            moves: self.moves(element.value("context")),
            lookahead: is_true(element.value("lookAhead")),
            first_non_space: is_true(element.value("firstNonSpace")),
            column: element
                .attribute("column")
                .and_then(|column| column.parse().ok()),
            children,
        })
    }
}

#[derive(Debug)]
struct Pattern {
    regex: Regex,
    /// Pandoc's look-behinds do not see what precedes the position where a
    /// match is tried. Line starts and word boundaries do.
    starts_blind: bool,
}

/// A pattern that matches at the position it is tried at, and nowhere else.
fn compile(
    pattern: &str,
    ignore_case: bool,
    minimal: bool,
    size_limit: Option<usize>,
) -> Option<Pattern> {
    // Pandoc has no named groups.
    let has_names = pattern.match_indices("(?").any(|(at, _)| {
        let rest = &pattern[at + 2..];
        rest.starts_with("P<")
            || rest.starts_with('<') && !rest.starts_with("<=") && !rest.starts_with("<!")
    });
    if has_names {
        return None;
    }
    let starts_blind = (pattern.contains("(?<=") || pattern.contains("(?<!"))
        && !["^", "\\b", "\\B"]
            .iter()
            .any(|look| pattern.contains(look));
    let pattern = translate(pattern);
    let flags = match (ignore_case, minimal) {
        (true, true) => "(?iU)",
        (true, false) => "(?i)",
        (false, true) => "(?U)",
        (false, false) => "",
    };
    // Without the empty alternative a failed match is tried again at every
    // later position. An empty match counts as none.
    let mut builder = RegexBuilder::new(&format!("\\G(?:{flags}(?:{pattern})|)"));
    builder.backtrack_limit(REGEX_BACKTRACK_LIMIT);
    if let Some(limit) = size_limit {
        builder.delegate_size_limit(limit);
    }
    Some(Pattern {
        regex: builder.build().ok()?,
        starts_blind,
    })
}

/// Spell what differs from Perl's notation: `[` inside a character class and
/// escapes of characters that need none.
fn translate(pattern: &str) -> String {
    let mut output = String::with_capacity(pattern.len());
    let mut characters = pattern.chars().peekable();
    let mut in_class = false;
    let mut class_start = false;
    while let Some(character) = characters.next() {
        let at_start = std::mem::take(&mut class_start);
        match character {
            '\\' => {
                let Some(next) = characters.next() else {
                    output.push_str("\\\\");
                    break;
                };
                match next {
                    '0' => {
                        let mut value = 0_u32;
                        while let Some(digit) =
                            characters.peek().and_then(|digit| digit.to_digit(8))
                        {
                            value = value.saturating_mul(8).saturating_add(digit);
                            characters.next();
                        }
                        output.push_str(&format!("\\x{{{value:x}}}"));
                    }
                    'b' if in_class => output.push_str("\\x08"),
                    next if next.is_ascii_alphanumeric() => {
                        output.push('\\');
                        output.push(next);
                    }
                    next if next.is_ascii_punctuation() => {
                        if matches!(next, '<' | '>') {
                            output.push(next);
                        } else {
                            output.push('\\');
                            output.push(next);
                        }
                    }
                    next => output.push(next),
                }
            }
            '[' if !in_class => {
                in_class = true;
                class_start = true;
                output.push('[');
            }
            '[' if characters.peek() == Some(&':') => {
                output.push('[');
                for next in characters.by_ref() {
                    output.push(next);
                    if next == ']' {
                        break;
                    }
                }
            }
            '[' => output.push_str("\\["),
            '^' if at_start => {
                class_start = true;
                output.push('^');
            }
            ']' if at_start => output.push_str("\\]"),
            ']' if in_class => {
                in_class = false;
                output.push(']');
            }
            '&' | '~' if in_class => {
                output.push('\\');
                output.push(character);
            }
            '-' if in_class && characters.peek() == Some(&'-') => output.push_str("\\-"),
            character => output.push(character),
        }
    }
    output
}

/// The tokens of `source` in the first of the definitions that has the class.
/// `None` means that no definition does.
pub fn tokenize_custom_definitions(
    definitions: &[CustomSyntaxDefinition],
    class: &str,
    source: &str,
) -> Result<Option<Vec<Token>>, CustomSyntaxError> {
    let Some(definition) = find_custom_syntax(definitions, class) else {
        return Ok(None);
    };
    if source.len() > MAX_CODE_BYTES {
        return Err(CustomSyntaxError::Limit(format!(
            "code block exceeds the {MAX_CODE_BYTES} byte custom syntax limit"
        )));
    }
    Tokenizer {
        language: &definition.language,
        definitions,
        fault: RefCell::default(),
        stack: vec![(0, Vec::new())],
        tokens: Vec::new(),
        steps: Cell::new(0),
        regexes: RefCell::default(),
    }
    .run(source)
    .map(Some)
}

type DynamicRegexes = HashMap<(bool, bool, String), Option<Arc<Pattern>>>;

/// What a context was entered with: the groups of the matched pattern.
type Captures = Vec<String>;

struct Tokenizer<'a> {
    language: &'a Language,
    definitions: &'a [CustomSyntaxDefinition],
    /// What is wrong with a rule that was tried.
    fault: RefCell<Option<String>>,
    stack: Vec<(usize, Captures)>,
    tokens: Vec<Token>,
    steps: Cell<usize>,
    /// Patterns made from captured text, by their flags and what they say.
    regexes: RefCell<DynamicRegexes>,
}

struct Match {
    length: usize,
    captures: Option<Captures>,
}

impl Tokenizer<'_> {
    fn run(mut self, source: &str) -> Result<Vec<Token>, CustomSyntaxError> {
        if source.is_empty() {
            return Ok(self.tokens);
        }
        let mut lines = source.split('\n').peekable();
        while let Some(line) = lines.next() {
            if line.len() > MAX_LINE_BYTES {
                return Err(CustomSyntaxError::Limit(format!(
                    "code line exceeds the {MAX_LINE_BYTES} byte syntax-highlighting limit"
                )));
            }
            let continues = self.line(line).map_err(CustomSyntaxError::Limit)?;
            if lines.peek().is_some() {
                super::push_token(&mut self.tokens, TokenKind::Normal, "\n");
            }
            if !continues {
                self.end_line(line.is_empty());
            }
            if let Some(fault) = self.fault.take() {
                return Err(CustomSyntaxError::Definition(fault));
            }
        }
        Ok(self.tokens)
    }

    fn context(&self) -> &Context {
        let index = self.stack.last().map_or(0, |(index, _)| *index);
        &self.language.contexts[index]
    }

    fn end_line(&mut self, is_empty: bool) {
        for _ in 0..MAX_CONTEXT_DEPTH {
            let context = self.context();
            let moves = if is_empty {
                context.line_empty.clone()
            } else {
                context.line_end.clone()
            };
            let before = self.stack.len();
            self.apply(&moves, None);
            // A context that is left may lie in another that ends as well.
            if self.stack.len() >= before {
                break;
            }
        }
    }

    fn apply(&mut self, moves: &[Move], captures: Option<&Captures>) {
        for step in moves {
            match step {
                Move::Pop if self.stack.len() > 1 => {
                    self.stack.pop();
                }
                Move::Pop => {}
                Move::Push(index) if self.stack.len() < MAX_CONTEXT_DEPTH => {
                    self.stack
                        .push((*index, captures.cloned().unwrap_or_default()));
                }
                Move::Push(_) => {}
                Move::Missing(target) if target.is_elsewhere(self.definitions) => {}
                Move::Missing(target) => {
                    let language = match target.language.as_str() {
                        "" => &self.language.name,
                        language => language,
                    };
                    let place = format!("({language:?},{:?})", target.context);
                    self.report(format!("Unknown syntax or context: {place}"));
                }
            }
        }
    }

    /// Returns whether the line goes on in the next one.
    fn line(&mut self, line: &str) -> Result<bool, String> {
        let language = self.language;
        let first_non_space = line.len() - line.trim_start().len();
        let mut position = 0;
        let mut idle = 0;
        let mut continues = false;
        while position < line.len() {
            if self.fault.borrow().is_some() {
                break;
            }
            if self.tokens.len() > MAX_CODE_TOKENS {
                return Err("code block exceeds the syntax-highlighting token limit".into());
            }
            let index = self.stack.last().map_or(0, |(index, _)| *index);
            let context = &language.contexts[index];
            let found = self.first_match(&context.rules, line, position, first_non_space)?;
            if let Some((rule, matched)) = found {
                let mut end = position + matched.length;
                continues = matches!(rule.matcher, Matcher::LineContinue(_));
                if !rule.lookahead && end > position {
                    if end < line.len()
                        && let Some((_, child)) =
                            self.first_match(&rule.children, line, end, first_non_space)?
                    {
                        end += child.length;
                    }
                    let kind = rule.kind;
                    super::push_token(&mut self.tokens, kind, &line[position..end]);
                    position = end;
                    idle = 0;
                } else {
                    idle += 1;
                }
                self.apply(&rule.moves, matched.captures.as_ref());
                if idle == 0 || idle < MAX_IDLE_MOVES && !rule.moves.is_empty() {
                    continue;
                }
            } else if let Some(moves) = &context.fallthrough
                && idle < MAX_IDLE_MOVES
            {
                idle += 1;
                self.apply(moves, None);
                continue;
            }
            let length = plain_length(&line[position..]);
            super::push_token(
                &mut self.tokens,
                context.kind,
                &line[position..position + length],
            );
            position += length;
            idle = 0;
            continues = false;
        }
        Ok(continues)
    }

    fn report(&self, fault: String) {
        self.fault.borrow_mut().get_or_insert(fault);
    }

    fn report_regex(&self, pattern: &str) {
        self.report(format!("Error compiling regex {pattern}"));
    }

    fn spend(&self, steps: usize) {
        self.steps.set(self.steps.get().saturating_add(steps));
    }

    fn spend_time(&self, time: Duration) {
        let steps = time.as_nanos() / STEP_TIME.as_nanos();
        self.spend(usize::try_from(steps).unwrap_or(usize::MAX));
    }

    fn dynamic_regex(
        &self,
        pattern: String,
        ignore_case: bool,
        minimal: bool,
    ) -> Option<Arc<Pattern>> {
        let mut regexes = self.regexes.borrow_mut();
        let key = (ignore_case, minimal, pattern);
        if let Some(regex) = regexes.get(&key) {
            return regex.clone();
        }
        self.spend(key.2.len());
        let start = Instant::now();
        let regex = compile(&key.2, ignore_case, minimal, Some(DYNAMIC_REGEX_BYTES)).map(Arc::new);
        self.spend_time(start.elapsed().saturating_mul(COMPILE_WEIGHT));
        if regexes.len() >= MAX_CACHED_REGEXES {
            regexes.clear();
        }
        regexes.insert(key, regex.clone());
        regex
    }

    fn regex_match(&self, pattern: &Pattern, line: &str, position: usize) -> Option<Match> {
        let (line, position) = if pattern.starts_blind {
            (&line[position..], 0)
        } else {
            (line, position)
        };
        let start = (line.len() > TIMED_LINE_BYTES).then(Instant::now);
        let result = pattern.regex.captures_from_pos(line, position);
        if let Some(start) = start {
            self.spend_time(start.elapsed());
        }
        let captures = match result {
            Ok(captures) => captures?,
            Err(_) => {
                self.spend(REGEX_STEPS);
                return None;
            }
        };
        let whole = captures.get(0)?;
        (whole.start() == position && whole.end() > position).then(|| Match {
            length: whole.end() - position,
            captures: Some(
                captures
                    .iter()
                    .map(|group| group.map_or("", |group| group.as_str()).to_owned())
                    .collect(),
            ),
        })
    }

    fn first_match<'r>(
        &self,
        rules: &'r [Rule],
        line: &str,
        position: usize,
        first_non_space: usize,
    ) -> Result<Option<(&'r Rule, Match)>, String> {
        let mut here = None;
        for rule in rules {
            self.spend(1);
            if self.steps.get() > MAX_STEPS {
                return Err("code block takes too long to highlight".into());
            }
            if rule.first_non_space && position != first_non_space
                || rule.column.is_some_and(|column| {
                    *here.get_or_insert_with(|| line[..position].chars().count()) != column
                })
            {
                continue;
            }
            if let Some(matched) = self.matches(&rule.matcher, line, position) {
                return Ok(Some((rule, matched)));
            }
            if self.fault.borrow().is_some() {
                break;
            }
        }
        Ok(None)
    }

    fn matches(&self, matcher: &Matcher, line: &str, position: usize) -> Option<Match> {
        let rest = &line[position..];
        let previous = line[..position].chars().next_back();
        let language = self.language;
        let first = rest.chars().next();
        let plain = |length: usize| {
            (length > 0).then_some(Match {
                length,
                captures: None,
            })
        };
        let captures = || {
            self.stack
                .last()
                .map_or(&[][..], |(_, captures)| captures.as_slice())
        };
        let digits = |text: &str, radix: u32| {
            text.bytes()
                .take_while(|byte| char::from(*byte).is_digit(radix))
                .count()
        };
        match matcher {
            Matcher::Char(character) => plain(if first == Some(*character) {
                character.len_utf8()
            } else {
                0
            }),
            Matcher::DynamicChar(group) => {
                let wanted = captures().get(*group)?.chars().next()?;
                plain(if first == Some(wanted) {
                    wanted.len_utf8()
                } else {
                    0
                })
            }
            Matcher::TwoChars(one, two) => {
                let mut characters = rest.chars();
                (characters.next() == Some(*one) && characters.next() == Some(*two))
                    .then(|| plain(one.len_utf8() + two.len_utf8()))?
            }
            Matcher::AnyChar(set) => plain(
                first
                    .filter(|first| set.contains(*first))
                    .map_or(0, char::len_utf8),
            ),
            Matcher::String {
                text,
                ignore_case,
                word,
            } => {
                let length = prefix_length(rest, text, *ignore_case)?;
                let bounded = !*word
                    || language.is_delimiter(previous)
                        && language.is_delimiter(rest[length..].chars().next());
                plain(if bounded { length } else { 0 })
            }
            Matcher::DynamicString(text) => {
                let text = fill(text, captures(), |capture| capture.to_owned());
                plain(prefix_length(rest, &text, false)?)
            }
            Matcher::Regex(regex) => self.regex_match(regex, line, position),
            Matcher::DynamicRegex {
                pattern,
                ignore_case,
                minimal,
            } => {
                let filled = fill(pattern, captures(), |capture| {
                    fancy_regex::escape(capture).into_owned()
                });
                let Some(regex) = self.dynamic_regex(filled, *ignore_case, *minimal) else {
                    self.report_regex(pattern);
                    return None;
                };
                self.regex_match(&regex, line, position)
            }
            Matcher::BrokenRegex(pattern) => {
                self.report_regex(pattern);
                None
            }
            Matcher::MissingRules(target) => {
                if !target.is_elsewhere(self.definitions) {
                    let context = &target.context;
                    let owner = match target.language.as_str() {
                        "" => &language.name,
                        owner => owner,
                    };
                    self.report(format!(
                        "IncludeRules in {} requires undefined context {context}##{owner}",
                        language.name
                    ));
                }
                None
            }
            Matcher::Keyword { list, ignore_case } => {
                let Some(words) = language.lists.get(list) else {
                    if !Target::new(list).is_elsewhere(self.definitions) {
                        self.report(format!("Keyword with unresolved list {list:?}"));
                    }
                    return None;
                };
                if !language.is_delimiter(previous) {
                    return None;
                }
                let end = rest
                    .find(|character| language.is_delimiter(Some(character)))
                    .unwrap_or(rest.len());
                let word = &rest[..end];
                let known = words.exact.contains(word)
                    || ignore_case.unwrap_or(language.ignores_keyword_case)
                        && words.lowercase.contains(&word.to_lowercase());
                plain(if known { end } else { 0 })
            }
            Matcher::Int | Matcher::Float | Matcher::Octal | Matcher::Hexadecimal
                if !language.is_delimiter(previous) =>
            {
                None
            }
            Matcher::Int => plain(digits(rest, 10)),
            Matcher::Float => plain(float_length(rest)?),
            Matcher::Octal => {
                let length = digits(rest, 8);
                plain(if rest.starts_with('0') && length > 1 {
                    length
                } else {
                    0
                })
            }
            Matcher::Hexadecimal => {
                let tail = rest
                    .strip_prefix("0x")
                    .or_else(|| rest.strip_prefix("0X"))?;
                let length = digits(tail, 16);
                plain(if length > 0 { length + 2 } else { 0 })
            }
            Matcher::CharEscape => plain(escape_length(rest)),
            Matcher::CharLiteral => {
                let inner = rest.strip_prefix('\'')?;
                let length = match escape_length(inner) {
                    0 => inner
                        .chars()
                        .next()
                        .filter(|character| !matches!(character, '\'' | '\\'))?
                        .len_utf8(),
                    length => length,
                };
                plain(if inner[length..].starts_with('\'') {
                    length + 2
                } else {
                    0
                })
            }
            Matcher::Range(open, close) => {
                let inner = rest.strip_prefix(*open)?;
                plain(open.len_utf8() + inner.find(*close)? + close.len_utf8())
            }
            Matcher::LineContinue(character) => {
                let mut characters = rest.chars();
                plain(
                    if characters.next() == Some(*character) && characters.next().is_none() {
                        character.len_utf8()
                    } else {
                        0
                    },
                )
            }
            Matcher::Spaces => plain(rest.len() - rest.trim_start().len()),
            Matcher::Identifier => {
                first.filter(|first| first.is_alphabetic() || *first == '_')?;
                plain(
                    rest.find(|character: char| !character.is_alphanumeric() && character != '_')
                        .unwrap_or(rest.len()),
                )
            }
        }
    }
}

/// The length of the text that is taken at once when no rule matches: a word
/// or one character.
fn plain_length(text: &str) -> usize {
    if text.starts_with(char::is_alphabetic) {
        text.find(|character: char| !character.is_alphanumeric())
            .unwrap_or(text.len())
    } else {
        text.chars().next().map_or(1, char::len_utf8)
    }
}

/// The length in `text` of the prefix that `prefix` matches.
fn prefix_length(text: &str, prefix: &str, ignore_case: bool) -> Option<usize> {
    if !ignore_case {
        return text.starts_with(prefix).then_some(prefix.len());
    }
    let mut length = 0;
    let mut characters = text.chars();
    for wanted in prefix.chars() {
        let found = characters.next()?;
        if !found.to_lowercase().eq(wanted.to_lowercase()) {
            return None;
        }
        length += found.len_utf8();
    }
    Some(length)
}

/// Put captured text in the place of `%1` to `%9`.
fn fill(pattern: &str, captures: &[String], quote: impl Fn(&str) -> String) -> String {
    let mut output = String::with_capacity(pattern.len());
    let mut characters = pattern.chars().peekable();
    while let Some(character) = characters.next() {
        let group = characters.peek().and_then(|digit| digit.to_digit(10));
        match group {
            Some(group) if character == '%' => {
                characters.next();
                if let Some(capture) = captures.get(group as usize) {
                    output.push_str(&quote(capture));
                }
            }
            _ => output.push(character),
        }
    }
    output
}

fn float_length(text: &str) -> Option<usize> {
    let count = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let whole = count(text);
    let fraction = count(text[whole..].strip_prefix('.')?);
    if whole + fraction == 0 {
        return None;
    }
    let length = whole + 1 + fraction;
    let Some(tail) = text[length..].strip_prefix(['e', 'E']) else {
        return Some(length);
    };
    let sign = usize::from(tail.starts_with(['+', '-']));
    Some(match count(&tail[sign..]) {
        0 => length,
        exponent => length + 1 + sign + exponent,
    })
}

/// The length of a C escape sequence, or 0.
fn escape_length(text: &str) -> usize {
    let Some(tail) = text.strip_prefix('\\') else {
        return 0;
    };
    let count = |text: &str, radix: u32, most: usize| {
        text.chars()
            .take(most)
            .take_while(|digit| digit.is_digit(radix))
            .count()
    };
    match tail.chars().next() {
        Some('a' | 'b' | 'e' | 'f' | 'n' | 'r' | 't' | 'v' | '"' | '\'' | '?' | '\\') => 2,
        Some('x' | 'X') => match count(&tail[1..], 16, usize::MAX) {
            0 => 0,
            length => length + 2,
        },
        Some('0') => 1 + count(tail, 8, 4),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::Target;

    #[test]
    fn languages_of_pandoc_are_elsewhere_and_others_are_missing() {
        for name in [
            "Alerts",
            "Apache Configuration",
            "C++",
            "Comments",
            "Debian Control",
            "Doxygen",
            "DoxygenLua",
            "GCCExtensions",
            "GNU Assembler",
            "HTML",
            "INI Files",
            "ISO C++",
            "Intel x86 (NASM)",
            "JavaScript React (JSX)",
            "Javadoc",
            "MIPS Assembler",
            "Modelines",
            "Mustache/Handlebars (HTML)",
            "PHP/PHP",
            "R documentation",
            "RELAX NG",
            "RelaxNG-Compact",
            "SPDX-Comments",
            "SQL (MySQL)",
            "SQL (PostgreSQL)",
            "Troff Mandoc",
            "Yacc/Bison",
            "nginx Configuration",
            "reStructuredText",
            "x.org Configuration",
        ] {
            let target = Target::new(&format!("Any##{name}"));
            assert!(target.is_elsewhere(&[]), "{name}");
        }
        for name in ["Any##Nope", "##Nope", "Nope", ""] {
            assert!(!Target::new(name).is_elsewhere(&[]), "{name}");
        }
    }
}
