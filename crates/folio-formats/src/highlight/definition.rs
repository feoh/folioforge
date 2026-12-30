//! Syntax definitions in the XML format of KDE's KSyntaxHighlighting: those
//! that come with the library and those that `--syntax-definition` names.
//! They hold contexts with rules that turn text into tokens and move to other
//! contexts.

use super::TokenKind;
use super::pattern::{FirstCharacters, Pattern, is_alphanumeric};
use crate::xml_tree::{self, Content, Element};
use folio_core::model::ValidationLimits;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

const MAX_DEFINITION_BYTES: usize = 1024 * 1024;
/// Text of a definition with its entities in place.
const MAX_EXPANDED_BYTES: usize = 4 * 1024 * 1024;
const MAX_ENTITY_DEPTH: usize = 16;
/// Entities put in place, which counts those that are empty.
const MAX_ENTITIES: usize = 200_000;
const MAX_RULES: usize = 20_000;

/// One language of a definition file.
#[derive(Clone, Debug)]
pub struct CustomSyntaxDefinition {
    pub(super) language: Arc<Language>,
}

impl PartialEq for CustomSyntaxDefinition {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.language, &other.language)
    }
}

#[derive(Debug)]
pub(super) struct Language {
    /// The name of the definition file, by which the language is known.
    short_name: String,
    pub(super) name: String,
    /// File name extensions.
    extensions: Vec<String>,
    pub(super) contexts: Vec<Context>,
    /// The places of the contexts by their names.
    pub(super) context_names: HashMap<String, usize>,
    pub(super) lists: HashMap<String, List>,
    delimiters: Characters,
    pub(super) ignores_keyword_case: bool,
}

/// The keywords of a list.
#[derive(Debug, Default)]
pub(super) struct List {
    words: Vec<String>,
    /// Lists of other languages whose keywords belong to this one.
    pub(super) includes: Vec<Target>,
    exact: OnceLock<HashSet<String>>,
    lowercase: OnceLock<HashSet<String>>,
}

impl List {
    pub(super) fn contains(&self, word: &str, ignore_case: bool) -> bool {
        let exact = (self.exact).get_or_init(|| self.words.iter().cloned().collect());
        if exact.contains(word) {
            return true;
        }
        let lowercase = || {
            let words = self.words.iter().map(|word| word.to_lowercase());
            words.collect::<HashSet<_>>()
        };
        ignore_case
            && (self.lowercase)
                .get_or_init(lowercase)
                .contains(&word.to_lowercase())
    }

    pub(super) fn first_characters(&self, ignore_case: bool) -> FirstCharacters {
        let mut first = FirstCharacters::default();
        for character in self.words.iter().filter_map(|word| word.chars().next()) {
            first.insert_with_case(character, ignore_case);
        }
        first
    }
}

/// A set of characters.
#[derive(Clone, Debug, Default)]
pub(super) struct Characters {
    ascii: u128,
    /// The other characters in order.
    others: Vec<char>,
}

impl FromIterator<char> for Characters {
    fn from_iter<T: IntoIterator<Item = char>>(characters: T) -> Self {
        let mut set = Self::default();
        for character in characters {
            if character.is_ascii() {
                set.ascii |= 1 << u32::from(character);
            } else {
                set.others.push(character);
            }
        }
        set.others.sort_unstable();
        set.others.dedup();
        set
    }
}

impl Characters {
    pub(super) fn contains(&self, character: char) -> bool {
        if character.is_ascii() {
            self.ascii & (1 << u32::from(character)) != 0
        } else {
            self.others.binary_search(&character).is_ok()
        }
    }

    pub(super) fn first_characters(&self) -> FirstCharacters {
        let mut first = FirstCharacters::default();
        for byte in (0..128_u8).filter(|byte| self.ascii & (1 << byte) != 0) {
            first.insert(char::from(byte));
        }
        for character in &self.others {
            first.insert(*character);
        }
        first
    }

    /// These without `weak` and with `additional` ones.
    fn adjusted(&self, weak: &str, additional: &str) -> Self {
        let mut set = self.clone();
        for character in weak.chars() {
            if character.is_ascii() {
                set.ascii &= !(1 << u32::from(character));
            } else {
                set.others.retain(|other| *other != character);
            }
        }
        for character in additional.chars().filter(char::is_ascii) {
            set.ascii |= 1 << u32::from(character);
        }
        set.others
            .extend(additional.chars().filter(|character| !character.is_ascii()));
        set.others.sort_unstable();
        set
    }

    /// Whether a word ends at this character, or at the end of the line.
    pub(super) fn delimit(&self, character: Option<char>) -> bool {
        character.is_none_or(|character| self.contains(character))
    }
}

#[derive(Debug)]
pub(super) struct Context {
    pub(super) kind: TokenKind,
    pub(super) rules: Vec<Arc<Rule>>,
    pub(super) line_end: Vec<Move>,
    pub(super) line_empty: Vec<Move>,
    pub(super) fallthrough: Option<Vec<Move>>,
}

#[derive(Debug)]
pub(super) struct Rule {
    pub(super) matcher: Matcher,
    pub(super) kind: TokenKind,
    pub(super) moves: Vec<Move>,
    pub(super) lookahead: bool,
    pub(super) first_non_space: bool,
    pub(super) column: Option<usize>,
    pub(super) children: Vec<Arc<Rule>>,
    /// The delimiters of words if they are not those of the language.
    delimiters: Option<Characters>,
}

impl Rule {
    pub(super) fn delimiters<'a>(&'a self, language: &'a Language) -> &'a Characters {
        self.delimiters.as_ref().unwrap_or(&language.delimiters)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Move {
    Pop,
    /// To a context of the same definition.
    Push(usize),
    /// To a context of another language, or one that the definition lacks.
    Elsewhere(Target),
}

/// `context##language`; the language is empty for the definition's own.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Target {
    pub(super) context: String,
    pub(super) language: String,
}

impl Target {
    fn new(text: &str) -> Self {
        let (context, language) = text.split_once("##").unwrap_or((text, ""));
        Self {
            context: context.to_owned(),
            language: language.to_owned(),
        }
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

impl std::fmt::Display for CustomSyntaxError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Definition(message) | Self::Limit(message)) = self;
        formatter.write_str(message)
    }
}

#[derive(Debug)]
pub(super) enum Matcher {
    Char(char),
    TwoChars(char, char),
    AnyChar(Characters),
    String {
        text: String,
        ignore_case: bool,
    },
    Word {
        text: String,
        ignore_case: bool,
    },
    /// Text that refers to what the context was entered with.
    DynamicString {
        text: String,
        ignore_case: bool,
    },
    DynamicChar(usize),
    Regex(Expression),
    /// The rules of a context. The flag says that what they leave normal gets
    /// the kind of the context that includes them.
    Rules(Move, bool),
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

/// A pattern, which is compiled when it is first tried.
#[derive(Debug)]
pub(super) struct Expression {
    pub(super) source: String,
    ignore_case: bool,
    minimal: bool,
    is_dynamic: bool,
    compiled: OnceLock<Option<Pattern>>,
}

impl Expression {
    /// `None` means that the pattern cannot be compiled.
    pub(super) fn pattern(&self) -> Option<&Pattern> {
        let compile = || {
            Pattern::new(
                &self.source,
                self.ignore_case,
                self.minimal,
                self.is_dynamic,
            )
        };
        self.compiled.get_or_init(compile).as_ref()
    }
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

/// The short name that Pandoc makes of a file name: lower case, without signs.
/// The character after a sign always stays, and so does a sign at the end.
fn short_name_of_file(file_name: &str) -> String {
    let mut name = String::new();
    let mut characters = file_name.chars();
    while let Some(character) = characters.next() {
        let kept = if is_alphanumeric(character) {
            character
        } else {
            characters.next().unwrap_or(character)
        };
        name.push(kept);
    }
    name.to_lowercase()
}

/// Read a definition file with this name, which goes without its extension.
pub fn parse_custom_syntax(
    source: &str,
    file_name: &str,
) -> Result<CustomSyntaxDefinition, String> {
    let short_name = short_name_of_file(file_name);
    let language = Arc::new(read_language(source, &short_name)?);
    Ok(CustomSyntaxDefinition { language })
}

pub(super) fn read_language(source: &str, short_name: &str) -> Result<Language, String> {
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
    Language::read(root, short_name)
}

/// Replace the entities that the document type declares. Definitions use them
/// for parts of patterns.
fn expand_entities(source: &str) -> Result<String, String> {
    let Some(start) = source.find("<!DOCTYPE") else {
        return Ok(source.to_owned());
    };
    let declaration = &source[start..];
    let open = declaration
        .find(['[', '>'])
        .ok_or("unclosed document type")?;
    let mut entities = HashMap::new();
    let mut end = open;
    if declaration[open..].starts_with('[') {
        end = open + 1 + read_entities(&declaration[open + 1..], &mut entities)?;
        end += declaration[end..]
            .find('>')
            .ok_or("unclosed document type")?;
    }
    let mut output = source[..start].to_owned();
    expand(&declaration[end + 1..], &entities, 0, &mut 0, &mut output)?;
    Ok(output)
}

/// Read the declarations inside a document type and return their length. The
/// values can hold the brackets that end the document type.
fn read_entities<'a>(
    subset: &'a str,
    entities: &mut HashMap<&'a str, &'a str>,
) -> Result<usize, String> {
    let mut position = 0;
    loop {
        let rest = subset[position..].trim_start();
        position = subset.len() - rest.len();
        if rest.starts_with(']') {
            return Ok(position);
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            let end = comment.find("-->").ok_or("unclosed comment")?;
            position += "<!--".len() + end + "-->".len();
            continue;
        }
        if !rest.starts_with("<!") {
            return Err("unclosed document type".into());
        }
        let mut end = 0;
        let mut value = None;
        loop {
            let mark = rest[end..]
                .find(['"', '\'', '>'])
                .ok_or("unclosed document type")?;
            end += mark;
            let quote = &rest[end..=end];
            if quote == ">" {
                break;
            }
            let length = rest[end + 1..]
                .find(quote)
                .ok_or("malformed entity declaration")?;
            value.get_or_insert((end, &rest[end + 1..end + 1 + length]));
            end += length + 2;
        }
        if let Some(entity) = rest.strip_prefix("<!ENTITY") {
            let entity = entity.trim_start();
            let name_end = entity
                .find(char::is_whitespace)
                .ok_or("malformed entity declaration")?;
            let external = "external entities are not supported in syntax definitions";
            let (value_start, value) = value.ok_or(external)?;
            let before_value = rest.len() - entity.len() + name_end;
            if !rest
                .get(before_value..value_start)
                .is_some_and(|between| between.trim().is_empty())
            {
                return Err(external.into());
            }
            // The first declaration of a name counts.
            entities.entry(&entity[..name_end]).or_insert(value);
        }
        position += end + 1;
    }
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
    // A quotation mark of a value does not end the attribute that uses it.
    let quotes = depth > 0 && !text.contains('<');
    let push = |text: &str, output: &mut String| {
        if quotes {
            output.push_str(&text.replace('"', "&quot;").replace('\'', "&apos;"));
        } else {
            output.push_str(text);
        }
    };
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        push(&rest[..start], output);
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
    push(rest, output);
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
    contexts: HashMap<String, usize>,
    kinds: HashMap<&'a str, TokenKind>,
    delimiters: Characters,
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
        let keywords = root
            .child("general")
            .and_then(|general| general.child("keywords"));
        let setting = |name: &str| keywords.and_then(|keywords| keywords.attribute(name));
        let mut reader = Reader {
            language: name,
            contexts: elements
                .iter()
                .enumerate()
                .map(|(index, context)| (context.value("name").to_owned(), index))
                .collect(),
            kinds,
            delimiters: DELIMITERS.chars().collect::<Characters>().adjusted(
                setting("weakDeliminator").unwrap_or_default(),
                setting("additionalDeliminator").unwrap_or_default(),
            ),
            rules: 0,
        };
        let contexts = elements
            .iter()
            .map(|element| reader.context(element))
            .collect::<Result<_, _>>()?;
        let lists = highlighting
            .named("list")
            .map(|list| {
                let own = |item: &Element| item.text().trim().to_owned();
                let words = List {
                    words: list.named("item").map(own).collect(),
                    // A list of the definition itself is not included.
                    includes: list
                        .named("include")
                        .map(|include| Target::new(include.text().trim()))
                        .filter(|target| !target.language.is_empty())
                        .collect(),
                    ..List::default()
                };
                (list.value("name").to_owned(), words)
            })
            .collect();
        Ok(Self {
            short_name: short_name.to_owned(),
            name: name.to_owned(),
            extensions,
            contexts,
            context_names: reader.contexts,
            lists,
            delimiters: reader.delimiters,
            ignores_keyword_case: setting("casesensitive")
                .or_else(|| root.attribute("casesensitive"))
                .is_some_and(is_false),
        })
    }
}

impl Reader<'_> {
    fn context(&mut self, element: &Element) -> Result<Context, String> {
        let own_kind = self.kind(element.value("attribute"));
        let rules = self.rules(element, own_kind)?;
        let line_end = self.moves(element.value("lineEndContext"));
        let line_empty = element
            .attribute("lineEmptyContext")
            .map_or_else(|| line_end.clone(), |moves| self.moves(moves));
        let fallthrough = match element.value("fallthroughContext") {
            "" | "#stay" => is_true(element.value("fallthrough")).then(|| vec![Move::Pop]),
            target => Some(self.moves(target)),
        };
        Ok(Context {
            kind: own_kind,
            rules,
            line_end,
            line_empty,
            fallthrough,
        })
    }

    fn kind(&self, attribute: &str) -> TokenKind {
        self.kinds
            .get(attribute)
            .copied()
            .unwrap_or(TokenKind::Normal)
    }

    /// The move to the context of a name, which can say `##` and a language
    /// after it. The language alone stands for its first context.
    fn target(&self, name: &str) -> Move {
        let own_name = match name.split_once("##") {
            Some(("", language)) if language == self.language => return Move::Push(0),
            Some((name, language)) if language == self.language => name,
            _ => name,
        };
        match self.contexts.get(own_name) {
            Some(index) => Move::Push(*index),
            None => Move::Elsewhere(Target::new(name)),
        }
    }

    /// `#pop#pop!Name`, `Name!Other` or `#stay`.
    fn moves(&self, target: &str) -> Vec<Move> {
        let mut moves = Vec::new();
        let mut rest = target.trim();
        while let Some(tail) = rest.strip_prefix("#pop") {
            moves.push(Move::Pop);
            rest = tail.strip_prefix('!').unwrap_or(tail);
        }
        let names = rest
            .split('!')
            .filter(|name| !matches!(*name, "" | "#stay"));
        moves.extend(names.map(|name| self.target(name)));
        moves
    }

    fn rules(&mut self, element: &Element, own_kind: TokenKind) -> Result<Vec<Arc<Rule>>, String> {
        element
            .elements()
            .map(|element| {
                self.rules += 1;
                if self.rules > MAX_RULES {
                    return Err("syntax definition has too many rules".into());
                }
                self.rule(element, own_kind).map(Arc::new)
            })
            .collect()
    }

    fn rule(&mut self, element: &Element, own_kind: TokenKind) -> Result<Rule, String> {
        let character = |name: &str| element.value(name).chars().next().unwrap_or('\0');
        let ignores_case = element.attribute("insensitive").map(is_true);
        let ignore_case = ignores_case.unwrap_or(false);
        let is_dynamic = is_true(element.value("dynamic"));
        let text = element.value("String").to_owned();
        let matcher = match element.name.as_str() {
            "IncludeRules" => Matcher::Rules(
                self.target(element.value("context")),
                is_true(element.value("includeAttrib")),
            ),
            "DetectChar" => match character("char").to_digit(10) {
                Some(group) if is_dynamic => Matcher::DynamicChar(group as usize),
                _ => Matcher::Char(character("char")),
            },
            "Detect2Chars" => Matcher::TwoChars(character("char"), character("char1")),
            "AnyChar" => Matcher::AnyChar(text.chars().collect()),
            "StringDetect" if is_dynamic => Matcher::DynamicString { text, ignore_case },
            "StringDetect" => Matcher::String { text, ignore_case },
            "WordDetect" => Matcher::Word { text, ignore_case },
            "RegExpr" => Matcher::Regex(Expression {
                source: text,
                ignore_case,
                minimal: is_true(element.value("minimal")),
                is_dynamic,
                compiled: OnceLock::new(),
            }),
            "keyword" => Matcher::Keyword {
                list: text,
                ignore_case: ignores_case,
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
        let weak = element.value("weakDeliminator");
        let additional = element.value("additionalDeliminator");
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
            children: self.rules(element, own_kind)?,
            delimiters: (!weak.is_empty() || !additional.is_empty())
                .then(|| self.delimiters.adjusted(weak, additional)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{expand_entities, short_name_of_file};

    /// Values observed with Pandoc 3.14.
    #[test]
    fn a_file_name_gives_a_short_name_without_signs() {
        for (file, name) in [
            ("MyDef", "mydef"),
            ("My Def_2.b", "mydef2b"),
            ("\u{c4}b\u{b2}C", "\u{e4}b\u{b2}c"),
            ("x\u{24b6}b\u{301}c", "xbc"),
            ("+A", "a"),
            ("++A", "+a"),
            ("A---b", "a-b"),
            ("A+", "a+"),
            ("+-", "-"),
        ] {
            assert_eq!(short_name_of_file(file), name, "{file}");
        }
    }

    #[test]
    fn a_document_type_ends_after_its_declarations() {
        let source = "<!DOCTYPE language [\n<!-- it's ]> -->\n\
            <!ENTITY e '[^]>]&f;'>\n<!ENTITY f \"'\">\n<!ENTITY f \"no\">\n] ><a b=\"&e;&g;\"/>";
        assert_eq!(
            expand_entities(source).unwrap(),
            "<a b=\"[^]>]&apos;&g;\"/>"
        );
        for (source, error) in [
            ("<!DOCTYPE a [<!ENTITY e \"x\"", "unclosed document type"),
            (
                "<!DOCTYPE a [<!ENTITY e \"x",
                "malformed entity declaration",
            ),
            ("<!DOCTYPE a [<!-- ]>", "unclosed comment"),
            (
                "<!DOCTYPE a [<!ENTITY e SYSTEM \"x\">]><a/>",
                "external entities are not supported in syntax definitions",
            ),
        ] {
            assert_eq!(expand_entities(source), Err(error.to_owned()));
        }
    }

    #[test]
    fn entities_cannot_grow_without_limit() {
        let mut source = String::from("<!DOCTYPE a [<!ENTITY e0 \"0123456789\">");
        for level in 1..12 {
            let previous = format!("&e{};", level - 1).repeat(10);
            source.push_str(&format!("<!ENTITY e{level} \"{previous}\">"));
        }
        source.push_str("]><a>&e11;</a>");
        assert!(
            expand_entities(&source)
                .unwrap_err()
                .contains("too much text")
        );
        let looped = "<!DOCTYPE a [<!ENTITY e \"&e;\">]><a>&e;</a>";
        assert!(expand_entities(looped).unwrap_err().contains("too deeply"));
    }
}
