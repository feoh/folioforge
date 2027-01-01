//! Splits code into tokens by the rules of syntax definitions.

use super::definition::{
    Context, CustomSyntaxDefinition, CustomSyntaxError, Language, List, Matcher, Move, Rule,
    Target, find_custom_syntax, read_language,
};
use super::lexers::{Before, is_word_character};
use super::pattern::{FirstCharacters, Pattern, is_alphanumeric};
use super::{MAX_CODE_TOKENS, MAX_LINE_BYTES, Token, TokenKind, prefix_length};
use super::{bundled, left_out, lexers};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

const MAX_CODE_BYTES: usize = 512 * 1024;
/// Rules tried and steps of patterns for one code block, over all its
/// positions. A longer block gets more of them for each byte.
pub(super) const MAX_STEPS: usize = 50_000_000;
const STEPS_PER_BYTE: usize = 100;
/// The steps for the comments of even the shortest code.
const MIN_COMMENT_STEPS: usize = 200_000;
const MAX_CONTEXT_DEPTH: usize = 100_000;
/// Contexts that the end of one line may enter.
const MAX_LINE_END_DEPTH: usize = 256;
/// Moves between contexts at one position. After more of them, Pandoc takes
/// the rest of the line as text of the context that it has reached.
const MAX_IDLE_MOVES: usize = 1_024;
const MAX_LIST_DEPTH: usize = 8;
/// Steps for a rule that is put in the place of an inclusion, which takes
/// memory for each context.
const RULE_STEPS: usize = 16;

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
    let origin = Origin {
        language: definition.language.clone(),
        is_custom: true,
    };
    Tokenizer::new(origin, definitions, MAX_STEPS)
        .run(source)
        .map(Some)
}

/// The tokens of `source` by the bundled definition of a language, which is
/// named as `highlighter_language` does. Long code may take more than `most_steps`.
/// `None` means that there is none.
pub(super) fn tokenize_bundled(
    reference: &str,
    source: &str,
    most_steps: usize,
) -> Option<Result<Vec<Token>, CustomSyntaxError>> {
    let origin = Origin {
        language: bundled::language_for_reference(reference)?,
        is_custom: false,
    };
    let most_steps = most_steps.max(source.len().saturating_mul(STEPS_PER_BYTE));
    Some(Tokenizer::new(origin, &[], most_steps).run(source))
}

/// Marks the comments of one block of code for its lexers, by bundled definitions,
/// and code of another language in it. All comments share a number of steps, and so
/// does all such code, however often a lexer starts anew.
pub(super) struct CommentMarks {
    /// The definitions that were used, by reference name.
    tokenizers: Vec<(&'static str, Tokenizer<'static>)>,
    steps: usize,
    most_steps: usize,
    code_length: usize,
    /// The languages of the code inside, by name.
    lent: Vec<(&'static str, Tokenizer<'static>)>,
    lent_steps: usize,
}

impl CommentMarks {
    /// For a block of code that has so many bytes.
    pub(super) fn new(code_length: usize) -> Self {
        Self {
            tokenizers: Vec::new(),
            steps: 0,
            most_steps: (code_length.saturating_mul(STEPS_PER_BYTE))
                .saturating_add(MIN_COMMENT_STEPS),
            code_length,
            lent: Vec::new(),
            lent_steps: 0,
        }
    }

    /// The tokens of the code in the language of this name that starts at `start` and
    /// goes on through `{code}` where the language leaves it alone, or to the end of
    /// the source. `None` means that the code reaches a limit.
    pub(super) fn code_in_jira(
        &mut self,
        name: &'static str,
        source: &str,
        start: usize,
        line_end: usize,
    ) -> Option<Vec<Token>> {
        let known = (self.lent.iter()).position(|(known, _)| *known == name);
        let index = known.unwrap_or_else(|| {
            let origin = Origin {
                language: Arc::new(definition_of_code_in_jira(name)),
                is_custom: false,
            };
            let mut tokenizer = Tokenizer::new(origin, &[], self.most_steps);
            tokenizer.comments = Rc::new(RefCell::new(Self::new(self.code_length)));
            tokenizer.last = Some(Place {
                language: 0,
                context: 2,
            });
            self.lent.push((name, tokenizer));
            self.lent.len() - 1
        });
        let tokenizer = &mut self.lent[index].1;
        tokenizer.steps.set(self.lent_steps);
        tokenizer.restart();
        let code = Place {
            language: 0,
            context: 1,
        };
        tokenizer.stack.push((code, Vec::new()));
        let result = tokenizer.read_from(source, start, line_end);
        self.lent_steps = tokenizer.steps.get();
        result.ok().map(|()| std::mem::take(&mut tokenizer.tokens))
    }

    /// The tokens of a comment, which are only those of its first part if the
    /// steps are spent or the definition fails.
    pub(super) fn tokens(&mut self, reference: &'static str, text: &str) -> Vec<Token> {
        if self.steps > self.most_steps {
            return Vec::new();
        }
        let known = (self.tokenizers.iter()).position(|(name, _)| *name == reference);
        let index = known.unwrap_or_else(|| {
            let language = bundled::language_for_reference(reference)
                .expect("the definitions for comments are bundled");
            let origin = Origin {
                language,
                is_custom: false,
            };
            let tokenizer = Tokenizer::new(origin, &[], self.most_steps);
            self.tokenizers.push((reference, tokenizer));
            self.tokenizers.len() - 1
        });
        let tokenizer = &mut self.tokenizers[index].1;
        tokenizer.steps.set(self.steps);
        tokenizer.restart();
        // What it has found before a failure is right.
        let _ = tokenizer.read(text);
        self.steps = tokenizer.steps.get();
        std::mem::take(&mut tokenizer.tokens)
    }
}

/// Rules for code between marks of Jira. The settings of the code are the first context,
/// to which the end `?>` of PHP leads back, the code is the second, and what follows it
/// the last.
fn definition_of_code_in_jira(name: &str) -> Language {
    // The context whose rules count, and where it goes when none of them matches.
    let (context, otherwise) = match name {
        "Bash" => ("", "Command"),
        "JavaScript" | "Swift" => ("Normal", ""),
        "Ruby" => ("Ruby", "Expr"),
        "YAML" => ("", "Lvl0Text"),
        // Without a context, it would wait for a mark such as `<?php`.
        "PHP/PHP" => ("code", ""),
        _ => ("", ""),
    };
    let otherwise = if otherwise.is_empty() {
        String::new()
    } else {
        format!(r##"fallthroughContext="{otherwise}##{name}""##)
    };
    let definition = format!(
        r##"<language name="Code in Jira" section="Markup" extensions="">
  <highlighting>
    <contexts>
      <context name="Settings" attribute="Text" lineEndContext="#stay">
        <DetectChar attribute="Mark" context="Code" char="}}"/>
        <DetectChar attribute="Mark" context="#stay" char="|"/>
        <DetectChar attribute="Text" context="Value" char="="/>
        <DetectIdentifier attribute="Name" context="#stay"/>
      </context>
      <context name="Code" attribute="Text" lineEndContext="#stay" {otherwise}>
        <StringDetect attribute="Mark" context="After" String="{{code}}"/>
        <IncludeRules context="{context}##{name}"/>
      </context>
      <context name="After" attribute="Text" lineEndContext="#stay"/>
      <context name="Value" attribute="Value" lineEndContext="#stay">
        <AnyChar context="#pop" String="|}}" lookAhead="true"/>
      </context>
    </contexts>
    <itemDatas>
      <itemData name="Text" defStyleNum="dsNormal"/>
      <itemData name="Mark" defStyleNum="dsDecVal"/>
      <itemData name="Name" defStyleNum="dsOthers"/>
      <itemData name="Value" defStyleNum="dsString"/>
    </itemDatas>
  </highlighting>
</language>"##
    );
    read_language(&definition, "code-in-jira").expect("the definition is right")
}

/// A language that the code uses.
struct Origin {
    language: Arc<Language>,
    /// Whether it is given with the document. The bundled definitions refer
    /// only to each other.
    is_custom: bool,
}

/// What a target stands for.
#[derive(Clone, Copy)]
enum Resolved {
    Context(Place),
    /// A context of a language that Pandoc has, but whose definition is not
    /// bundled. A lexer stands for its rules where they are included; a move to a
    /// context of which nothing is known counts as absent.
    LeftOut,
    Missing,
}

/// A context: the number of its language and its own.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Place {
    language: usize,
    context: usize,
}

/// The rules of a context with included ones in place.
struct Rules {
    entries: Vec<Entry>,
    /// The lexer of a language whose rules are included here but whose
    /// definition is not bundled. It takes what no rule matches.
    lexer: Option<&'static str>,
    /// The rules that can match text which begins with an ASCII character,
    /// by the character, and last those for all others.
    by_first: RefCell<Vec<Option<Rc<[usize]>>>>,
}

struct Entry {
    /// The language that the rule comes from.
    language: usize,
    rule: Arc<Rule>,
    kind: TokenKind,
    first: FirstCharacters,
}

/// The groups of the last pattern that led to a context or matched in it.
type Captures = Vec<Option<String>>;

/// The number of a language and the name of one of its lists.
type ListName = (usize, String);

struct Tokenizer<'a> {
    definitions: &'a [CustomSyntaxDefinition],
    origins: Vec<Origin>,
    /// What targets stand for where rules are included, and where they are moved to.
    targets: HashMap<(usize, Target, bool), Resolved>,
    rules: HashMap<Place, Rc<Rules>>,
    /// The lists of a keyword rule: its own and those that it includes.
    lists: HashMap<ListName, Rc<[ListName]>>,
    /// What is wrong with a rule that was tried.
    fault: RefCell<Option<String>>,
    stack: Vec<(Place, Captures)>,
    borrowed: Option<Borrowed>,
    /// For the lexers that lend their rules.
    comments: Rc<RefCell<CommentMarks>>,
    /// The patterns that match nothing in the rest of the line.
    exhausted: RefCell<HashSet<*const Pattern>>,
    tokens: Vec<Token>,
    steps: Cell<usize>,
    most_steps: usize,
    /// The context in which nothing more is read.
    last: Option<Place>,
}

/// Tokens that a lexer gives to the code from `start` on, as long as the rules of
/// one context match nothing in it.
struct Borrowed {
    lexer: &'static str,
    place: Place,
    /// What comes before `start` on its line.
    before: Before,
    start: usize,
    /// How much of the code the lexer has seen.
    window: usize,
    tokens: Vec<Token>,
    /// The strings, comments and the like, from `start` on. No other rule counts
    /// inside them.
    enclosed: Vec<Range<usize>>,
    /// The current token and how much of it is taken.
    current: usize,
    taken: usize,
    position: usize,
    /// Whether the last piece was cut off at the end of a line.
    is_cut: bool,
    comments: Rc<RefCell<CommentMarks>>,
}

/// What a lexer has next.
struct Piece {
    kind: TokenKind,
    length: usize,
    /// Nothing that the lexer has seen comes after it.
    is_last: bool,
}

/// How much code a lexer sees at first. It gets twice as much each time that
/// this is not enough, so short pieces of code cost little.
const FIRST_WINDOW: usize = 256;
/// How much of a long line the lexers for reStructuredText and PHP see after the
/// position, because a mark counts only with its end.
const LOOK_AHEAD: usize = 1024;

impl Borrowed {
    fn new(
        lexer: &'static str,
        place: Place,
        source: &str,
        start: usize,
        before: Before,
        comments: &Rc<RefCell<CommentMarks>>,
    ) -> Self {
        let mut borrowed = Self {
            lexer,
            place,
            before,
            start,
            window: 0,
            tokens: Vec::new(),
            enclosed: Vec::new(),
            current: 0,
            taken: 0,
            position: start,
            is_cut: false,
            comments: comments.clone(),
        };
        borrowed.widen(source, FIRST_WINDOW);
        borrowed
    }

    fn widen(&mut self, source: &str, window: usize) {
        let code = &source[self.start..];
        self.window = (window..code.len())
            .find(|end| code.is_char_boundary(*end))
            .unwrap_or(code.len());
        let before = self.before.length;
        let seen = &source[self.start - before..self.start + self.window];
        let (tokens, enclosed) =
            lexers::lex(self.lexer, seen, self.before, self.comments.clone()).unwrap_or_default();
        self.tokens = tokens;
        let enclosed = enclosed.into_iter();
        self.enclosed = enclosed
            .map(|part| part.start - before..part.end - before)
            .collect();
        self.current = 0;
        self.taken = 0;
        self.advance(self.position - self.start);
    }

    fn advance(&mut self, length: usize) {
        self.taken += length;
        while let Some(token) = self.tokens.get(self.current)
            && self.taken >= token.text.len()
        {
            self.taken -= token.text.len();
            self.current += 1;
        }
    }

    /// Follow the code to `position` if only white space comes before it.
    fn reaches(&mut self, source: &str, place: Place, position: usize) -> bool {
        let is_next = self.place == place
            && self.position <= position
            && source[self.position..position].trim_start().is_empty();
        if is_next && self.position < position {
            self.advance(position - self.position);
            self.position = position;
            // What the lexer has not seen may still belong to a string.
            while self.start + self.window <= position && self.start + self.window < source.len() {
                self.widen(source, self.window.saturating_mul(2));
            }
        }
        is_next
    }

    /// The first string or the like that does not end before the position.
    fn next_enclosed(&self) -> Option<&Range<usize>> {
        let position = self.position - self.start;
        let next = (self.enclosed).partition_point(|part| part.end <= position);
        self.enclosed.get(next)
    }

    /// Whether the position is inside a string or another token in which no
    /// other rule counts.
    fn is_inside_token(&self) -> bool {
        let token = self.tokens.get(self.current);
        let position = self.position - self.start;
        (self.next_enclosed()).is_some_and(|part| part.start < position)
            || self.is_cut && self.taken > 0 && token.is_some_and(|token| !is_divisible(token.kind))
    }

    /// What comes next: a word of a token that can stand for several, or the rest
    /// of another token. Strings that follow each other are one token, of which
    /// each is a piece.
    fn piece(&self) -> Option<Piece> {
        let token = self.tokens.get(self.current)?;
        let rest = &token.text[self.taken..];
        let position = self.position - self.start;
        let length = match self.next_enclosed() {
            Some(part) if part.start <= position => rest.len().min(part.end - position),
            _ if is_divisible(token.kind) => plain_length(rest),
            Some(part) => rest.len().min(part.start - position),
            None => rest.len(),
        };
        // The text of a desktop entry that no rule matches is a key, unless the rules
        // are in a context of another language.
        let kind = match token.kind {
            TokenKind::Type if self.lexer == ".desktop" => TokenKind::Normal,
            kind => kind,
        };
        Some(Piece {
            kind,
            length,
            is_last: self.current + 1 == self.tokens.len() && length == rest.len(),
        })
    }

    /// Whether the position is in a part in which no other rule counts, or at its
    /// start.
    fn is_enclosed(&self) -> bool {
        let position = self.position - self.start;
        (self.next_enclosed()).is_some_and(|part| part.start <= position)
    }

    /// Let the lexer see enough of the code for the next piece.
    fn look_ahead(&mut self, source: &str) {
        let code = &source.as_bytes()[self.start..];
        // A piece at the end of what the lexer has seen may go on after it.
        let least = match self.lexer {
            "restructuredtext" | "php page" | "php source" | "php start" => LOOK_AHEAD,
            // What follows a word, after a space, can decide what it is.
            _ => 64,
        };
        while self.window < code.len() {
            let seen = &code[self.position - self.start..self.window];
            let sees_line = seen.len() >= least || seen.contains(&b'\n');
            if sees_line && self.piece().is_some_and(|piece| !piece.is_last) {
                break;
            }
            self.widen(source, self.window.saturating_mul(2));
        }
    }

    /// Take the next token, or its part before the end of the line.
    fn next(&mut self, line_end: usize) -> (TokenKind, usize) {
        let most = line_end - self.position;
        let piece = self.piece().unwrap_or(Piece {
            kind: TokenKind::Normal,
            length: most,
            is_last: true,
        });
        let length = piece.length.min(most);
        self.is_cut = length < piece.length;
        self.advance(length);
        self.position += length;
        (piece.kind, length)
    }
}

/// Whether Pandoc finds such a token with a pattern that has groups of its own,
/// so that those of the pattern which led to the context are lost. This makes
/// Markdown miss the end of a fenced block after a number in PHP or a reference
/// in reStructuredText.
fn forgets_groups(lexer: &str, kind: TokenKind, text: &str) -> bool {
    match (lexer, kind) {
        // But not a fraction after a name, such as `.5` in `$a.5`.
        ("php page" | "php source" | "php start", TokenKind::Number | TokenKind::Float) => {
            !text.starts_with('.')
        }
        // References, but neither those to notes nor addresses.
        ("restructuredtext", TokenKind::Tag) => {
            text.starts_with('`') || text.chars().all(is_word_character)
        }
        // Explicit markup. The definition of a substitution has no such pattern, and
        // that of a block of code belongs to the block.
        ("restructuredtext", TokenKind::Type) => {
            let mark = text.trim_start();
            let starts_code = [".. code::", ".. code-block::"]
                .iter()
                .any(|mark| text.starts_with(mark));
            mark.starts_with("__ ")
                || mark.starts_with(".. ") && !mark.starts_with(".. |") && !starts_code
        }
        _ => false,
    }
}

/// Whether a token can stand for several that are next to each other.
fn is_divisible(kind: TokenKind) -> bool {
    matches!(kind, TokenKind::Normal | TokenKind::Operator)
}

struct Match {
    length: usize,
    groups: Vec<Option<(usize, usize)>>,
}

/// A line and a position in it.
#[derive(Clone, Copy)]
struct Cursor<'l> {
    line: &'l str,
    position: usize,
    first_non_space: usize,
}

const TOO_LONG: &str = "code block takes too long to highlight";

impl<'a> Tokenizer<'a> {
    fn new(origin: Origin, definitions: &'a [CustomSyntaxDefinition], most_steps: usize) -> Self {
        let start = Place {
            language: 0,
            context: 0,
        };
        Self {
            definitions,
            origins: vec![origin],
            targets: HashMap::new(),
            rules: HashMap::new(),
            lists: HashMap::new(),
            fault: RefCell::default(),
            stack: vec![(start, Vec::new())],
            borrowed: None,
            comments: Rc::new(RefCell::new(CommentMarks::new(0))),
            exhausted: RefCell::default(),
            tokens: Vec::new(),
            steps: Cell::new(0),
            most_steps,
            last: None,
        }
    }

    fn run(mut self, source: &str) -> Result<Vec<Token>, CustomSyntaxError> {
        self.comments = Rc::new(RefCell::new(CommentMarks::new(source.len())));
        self.read(source)?;
        Ok(self.tokens)
    }

    /// Forget the code that was read, but neither the rules nor the steps.
    fn restart(&mut self) {
        self.stack.truncate(1);
        self.stack[0].1.clear();
        self.borrowed = None;
        self.fault.take();
        self.tokens.clear();
    }

    fn read(&mut self, source: &str) -> Result<(), CustomSyntaxError> {
        let line_end = source.find('\n').unwrap_or(source.len());
        self.read_from(source, 0, line_end)
    }

    /// Read the code from `start`, whose line ends at `line_end`. What comes before it
    /// on the line can matter to rules.
    fn read_from(
        &mut self,
        source: &str,
        start: usize,
        line_end: usize,
    ) -> Result<(), CustomSyntaxError> {
        if start == source.len() {
            return Ok(());
        }
        let before = &source[..start];
        let mut line_start = before.rfind('\n').map_or(0, |end| end + 1);
        let mut position = start - line_start;
        let mut next_end = Some(line_end);
        while let Some(line_end) = next_end {
            let line = &source[line_start..line_end];
            if line.len() > MAX_LINE_BYTES {
                return Err(CustomSyntaxError::Limit(format!(
                    "code line exceeds the {MAX_LINE_BYTES} byte syntax-highlighting limit"
                )));
            }
            let continues = self
                .line(source, line_start, line, position)
                .map_err(CustomSyntaxError::Limit)?;
            if self.last.is_some_and(|last| last == self.place()) {
                break;
            }
            line_start = line_end + 1;
            position = 0;
            next_end = source.get(line_start..).map(|rest| {
                let length = rest.find('\n').unwrap_or(rest.len());
                line_start + length
            });
            if next_end.is_some() {
                super::push_token(&mut self.tokens, TokenKind::Normal, "\n");
            }
            if !continues {
                self.end_line(line.is_empty());
            }
            if let Some(fault) = self.fault.take() {
                return Err(CustomSyntaxError::Definition(fault));
            }
        }
        Ok(())
    }

    fn place(&self) -> Place {
        self.stack.last().map_or(
            Place {
                language: 0,
                context: 0,
            },
            |(place, _)| *place,
        )
    }

    fn language(&self, index: usize) -> Arc<Language> {
        self.origins[index].language.clone()
    }

    fn resolve(&mut self, from: usize, target: &Target, includes: bool) -> Resolved {
        let key = (from, target.clone(), includes);
        if let Some(resolved) = self.targets.get(&key) {
            return *resolved;
        }
        let resolved = self.find(from, target, includes);
        self.targets.insert(key, resolved);
        resolved
    }

    fn find(&mut self, from: usize, target: &Target, includes: bool) -> Resolved {
        let name = &target.language;
        let Some(language) = self.find_language(from, name) else {
            // Included rules of its first contexts are those of its lexer.
            let counts = !includes || left_out::has_rules(name, &target.context);
            if counts && let Some(place) = self.find_left_out(target) {
                return Resolved::Context(place);
            }
            return if bundled::is_left_out(name) {
                Resolved::LeftOut
            } else {
                Resolved::Missing
            };
        };
        let context = if target.context.is_empty() {
            Some(0)
        } else {
            let names = &self.origins[language].language.context_names;
            names.get(&target.context).copied()
        };
        context.map_or(Resolved::Missing, |context| {
            Resolved::Context(Place { language, context })
        })
    }

    /// The context that a move leads to in a language whose definition is not bundled,
    /// if what Pandoc does there is known.
    fn find_left_out(&mut self, target: &Target) -> Option<Place> {
        let name = &target.language;
        if !bundled::is_left_out(name) {
            return None;
        }
        let context = left_out::context_of_move(name, &target.context)?;
        // No given or bundled language has the name, or it would count.
        let known = (self.origins.iter())
            .position(|origin| !origin.is_custom && origin.language.name == *name);
        let language = known.unwrap_or_else(|| {
            self.origins.push(Origin {
                language: Arc::new(left_out::definition(name)),
                is_custom: false,
            });
            self.origins.len() - 1
        });
        let names = &self.origins[language].language.context_names;
        let place = Place {
            language,
            context: names[context],
        };
        if let Some(lexer) = left_out::lexer_after_move(name, context) {
            let mut rules = Rules::new(Vec::new());
            rules.lexer = Some(lexer);
            self.rules.insert(place, Rc::new(rules));
        }
        Some(place)
    }

    /// The number of the language with a name, or of the one that asks.
    fn find_language(&mut self, from: usize, name: &str) -> Option<usize> {
        if name.is_empty() {
            return Some(from);
        }
        let custom = (self.definitions.iter())
            .map(|definition| &definition.language)
            .find(|language| self.origins[from].is_custom && language.name == name)
            .cloned();
        let origin = Origin {
            is_custom: custom.is_some(),
            language: custom.or_else(|| bundled::language(name))?,
        };
        let known =
            (self.origins.iter()).position(|known| Arc::ptr_eq(&known.language, &origin.language));
        Some(known.unwrap_or_else(|| {
            self.origins.push(origin);
            self.origins.len() - 1
        }))
    }

    fn end_line(&mut self, is_empty: bool) {
        let most = self.stack.len() + MAX_LINE_END_DEPTH;
        let mut seen = HashSet::new();
        // The end of a line ends the context that it leads to as well.
        while self.stack.len() <= most && seen.insert((self.place(), self.stack.len())) {
            let place = self.place();
            let language = self.language(place.language);
            let context = &language.contexts[place.context];
            let moves = if is_empty {
                &context.line_empty
            } else {
                &context.line_end
            };
            self.spend(1);
            self.apply(place.language, moves);
        }
    }

    /// Follow the moves of a rule or context of the language `from`.
    fn apply(&mut self, from: usize, moves: &[Move]) {
        for step in moves {
            let place = match step {
                Move::Pop => {
                    if self.stack.len() > 1 {
                        self.stack.pop();
                    }
                    continue;
                }
                Move::Push(context) => Place {
                    language: from,
                    context: *context,
                },
                Move::Elsewhere(target) => match self.resolve(from, target, false) {
                    Resolved::Context(place) => place,
                    Resolved::LeftOut => continue,
                    Resolved::Missing => {
                        let language = self.owner(from, target);
                        let place = format!("({language:?},{:?})", target.context);
                        self.report(format!("Unknown syntax or context: {place}"));
                        continue;
                    }
                },
            };
            if self.stack.len() < MAX_CONTEXT_DEPTH {
                self.stack.push((place, Vec::new()));
            }
        }
    }

    fn owner(&self, from: usize, target: &Target) -> String {
        match target.language.as_str() {
            "" => self.origins[from].language.name.clone(),
            owner => owner.to_owned(),
        }
    }

    /// Returns whether the line goes on in the next one.
    fn line(
        &mut self,
        source: &str,
        line_start: usize,
        line: &str,
        position: usize,
    ) -> Result<bool, String> {
        let mut cursor = Cursor {
            line,
            position,
            first_non_space: line.len() - line.trim_start().len(),
        };
        self.exhausted.get_mut().clear();
        let mut idle = 0;
        let mut continues = false;
        while cursor.position < line.len() {
            if self.fault.borrow().is_some() {
                break;
            }
            if self.tokens.len() > MAX_CODE_TOKENS {
                return Err("code block exceeds the syntax-highlighting token limit".into());
            }
            let place = self.place();
            if self.last == Some(place) {
                break;
            }
            let position = cursor.position;
            let rules = self.rules(place);
            let language = self.language(place.language);
            let context: &Context = &language.contexts[place.context];
            if idle > MAX_IDLE_MOVES {
                super::push_token(&mut self.tokens, context.kind, &line[position..]);
                return Ok(false);
            }
            let is_inside_token = (self.borrowed.as_mut()).is_some_and(|borrowed| {
                borrowed.reaches(source, place, line_start + position) && borrowed.is_inside_token()
            });
            let found = if is_inside_token {
                None
            } else {
                self.first_match(&rules, cursor)?
            };
            if let Some((entry, matched)) = found {
                let rule = &entry.rule;
                // White space changes nothing for the lexer.
                if !matches!(rule.matcher, Matcher::Spaces) || !rule.moves.is_empty() {
                    self.borrowed = None;
                }
                let mut end = position + matched.length;
                continues = matches!(rule.matcher, Matcher::LineContinue(_));
                if !rule.lookahead && end > position {
                    if end < line.len() && !rule.children.is_empty() {
                        let children = self.flatten(entry.language, &rule.children);
                        let after = Cursor {
                            position: end,
                            ..cursor
                        };
                        if let Some((_, child)) = self.first_match(&children, after)? {
                            end += child.length;
                        }
                    }
                    super::push_token(&mut self.tokens, entry.kind, &line[position..end]);
                    cursor.position = end;
                    idle = 0;
                } else {
                    idle += 1;
                }
                self.apply(entry.language, &rule.moves);
                // The groups of a pattern belong to the context that it leads to. One
                // of which no group took part leaves those of before.
                if matched.groups.iter().skip(1).any(Option::is_some)
                    && let Some((_, captures)) = self.stack.last_mut()
                {
                    let text = &line[position..];
                    *captures = (matched.groups.iter())
                        .map(|group| group.map(|(start, end)| text[start..end].to_owned()))
                        .collect();
                }
                continue;
            }
            if let Some(lexer) = rules.lexer {
                let (kind, length, is_enclosed) = self.borrow(lexer, source, line_start, cursor);
                let text = &line[position..position + length];
                // The end of PHP leaves the context that has borrowed its rules.
                if !is_inside_token
                    && kind == TokenKind::Keyword
                    && text == "?>"
                    && matches!(lexer, "php page" | "php source" | "php start")
                {
                    self.borrowed = None;
                    if lexer != "php source" {
                        super::push_token(&mut self.tokens, kind, text);
                        cursor.position += length;
                        idle = 0;
                    } else if self.stack.len() == 1 {
                        // Nothing takes the mark.
                        idle = MAX_IDLE_MOVES;
                    }
                    idle += usize::from(lexer == "php source");
                    self.apply(place.language, &[Move::Pop]);
                    continue;
                }
                if !is_enclosed
                    && forgets_groups(lexer, kind, text)
                    && let Some((_, captures)) = self.stack.last_mut()
                {
                    captures.clear();
                }
                let kind = match kind {
                    // Emphasis is plain even in a comment.
                    TokenKind::Normal if lexer == "restructuredtext" && is_enclosed => kind,
                    TokenKind::Normal => context.kind,
                    kind => kind,
                };
                super::push_token(&mut self.tokens, kind, text);
                cursor.position += length;
                idle = 0;
                continues = false;
                continue;
            }
            if let Some(moves) = &context.fallthrough {
                idle += 1;
                self.spend(1);
                self.apply(place.language, moves);
                continue;
            }
            let length = plain_length(&line[position..]);
            let text = &line[position..position + length];
            super::push_token(&mut self.tokens, context.kind, text);
            cursor.position += length;
            idle = 0;
            continues = false;
        }
        Ok(continues)
    }

    /// The kind and length of the next token of a lexer, at most to the end of the
    /// line, and whether it is in a part in which no other rule counts.
    fn borrow(
        &mut self,
        lexer: &'static str,
        source: &str,
        line_start: usize,
        cursor: Cursor<'_>,
    ) -> (TokenKind, usize, bool) {
        let place = self.place();
        let position = line_start + cursor.position;
        let known = self
            .borrowed
            .take()
            .and_then(|mut known| known.reaches(source, place, position).then_some(known));
        let mut borrowed = known.unwrap_or_else(|| {
            self.spend(FIRST_WINDOW);
            let before = Before {
                length: cursor.position,
                is_blank: cursor.position <= cursor.first_non_space,
            };
            Borrowed::new(lexer, place, source, position, before, &self.comments)
        });
        let window = borrowed.window;
        borrowed.look_ahead(source);
        let is_enclosed = borrowed.is_enclosed();
        let (kind, length) = borrowed.next(line_start + cursor.line.len());
        self.spend(borrowed.window - window);
        self.borrowed = Some(borrowed);
        (kind, length, is_enclosed)
    }

    fn report(&self, fault: String) {
        self.fault.borrow_mut().get_or_insert(fault);
    }

    fn spend(&self, steps: usize) {
        self.steps.set(self.steps.get().saturating_add(steps));
    }

    fn rules(&mut self, place: Place) -> Rc<Rules> {
        if let Some(rules) = self.rules.get(&place) {
            return rules.clone();
        }
        let language = self.language(place.language);
        let mut included = HashSet::from([place]);
        let own = &language.contexts[place.context].rules;
        let mut rules = Rules::new(Vec::new());
        self.collect(place.language, own, &mut included, &mut rules);
        let rules = Rc::new(rules);
        self.rules.insert(place, rules.clone());
        rules
    }

    fn flatten(&mut self, language: usize, rules: &[Arc<Rule>]) -> Rules {
        let mut flat = Rules::new(Vec::new());
        self.collect(language, rules, &mut HashSet::new(), &mut flat);
        flat
    }

    /// Collect rules with included ones in place. A context that is included
    /// again has nothing to add: its rules have failed by then.
    fn collect(
        &mut self,
        language: usize,
        rules: &[Arc<Rule>],
        included: &mut HashSet<Place>,
        output: &mut Rules,
    ) {
        // Rules that are still to come, with the language that they are from
        // and the kind that takes the place of normal text.
        let own = rules.to_vec();
        let mut pending = vec![(language, TokenKind::Normal, own.into_iter())];
        while let Some((language, normal, rules)) = pending.last_mut() {
            let (language, normal) = (*language, *normal);
            let Some(rule) = rules.next() else {
                pending.pop();
                continue;
            };
            self.spend(RULE_STEPS);
            let place = match &rule.matcher {
                Matcher::Rules(Move::Push(context), _) => Some(Place {
                    language,
                    context: *context,
                }),
                Matcher::Rules(Move::Elsewhere(target), _) => {
                    match self.resolve(language, target, true) {
                        Resolved::Context(place) => Some(place),
                        Resolved::LeftOut => {
                            output.lexer = output.lexer.or_else(|| {
                                bundled::lexer_of_context(&target.language, &target.context)
                            });
                            continue;
                        }
                        Resolved::Missing => None,
                    }
                }
                _ => None,
            };
            if let Some(place) = place {
                if included.insert(place) {
                    let origin = self.language(place.language);
                    let rules = origin.contexts[place.context].rules.clone();
                    let passes_kind = matches!(rule.matcher, Matcher::Rules(_, true));
                    let normal = match rule.kind {
                        kind if passes_kind && kind != TokenKind::Normal => kind,
                        _ => normal,
                    };
                    pending.push((place.language, normal, rules.into_iter()));
                }
                continue;
            }
            let first = self.first_characters(language, &rule);
            output.entries.push(Entry {
                language,
                kind: if rule.kind == TokenKind::Normal {
                    normal
                } else {
                    rule.kind
                },
                rule,
                first,
            });
        }
    }

    fn first_characters(&mut self, language: usize, rule: &Rule) -> FirstCharacters {
        let mut first = FirstCharacters::default();
        match &rule.matcher {
            Matcher::Char(character)
            | Matcher::TwoChars(character, _)
            | Matcher::Range(character, _)
            | Matcher::LineContinue(character) => first.insert(*character),
            Matcher::AnyChar(set) => return set.first_characters(),
            Matcher::String { text, ignore_case } | Matcher::Word { text, ignore_case } => {
                if let Some(character) = text.chars().next() {
                    first.insert_with_case(character, *ignore_case);
                }
            }
            // A pattern that is wrong is reported when it is tried.
            Matcher::Regex(expression) => {
                return expression
                    .pattern()
                    .map_or(FirstCharacters::ANY, |pattern| pattern.first_characters());
            }
            Matcher::Keyword { list, ignore_case } => {
                let own = self.language(language);
                let lists = self.lists(language, list);
                if lists.is_empty() {
                    return FirstCharacters::ANY;
                }
                let ignore_case = ignore_case.unwrap_or(own.ignores_keyword_case);
                for (language, list) in lists.iter() {
                    if let Some(list) = self.origins[*language].language.lists.get(list) {
                        first = first.union(list.first_characters(ignore_case));
                    }
                }
            }
            Matcher::Rules(..) | Matcher::DynamicString { .. } | Matcher::DynamicChar(_) => {
                return FirstCharacters::ANY;
            }
            Matcher::Int | Matcher::Hexadecimal | Matcher::Octal => {
                ('0'..='9').for_each(|digit| first.insert(digit));
            }
            Matcher::Float => {
                first.insert('.');
                ('0'..='9').for_each(|digit| first.insert(digit));
            }
            Matcher::CharEscape => first.insert('\\'),
            Matcher::CharLiteral => first.insert('\''),
            Matcher::Spaces => ['\t', '\n', '\x0b', '\x0c', '\r', ' ']
                .into_iter()
                .for_each(|space| first.insert(space)),
            Matcher::Identifier => {
                first.insert('_');
                ('a'..='z')
                    .chain('A'..='Z')
                    .for_each(|letter| first.insert(letter));
            }
        }
        first
    }

    /// The lists of a keyword rule, or none if the language lacks its list.
    fn lists(&mut self, language: usize, name: &str) -> Rc<[ListName]> {
        let key = (language, name.to_owned());
        if let Some(lists) = self.lists.get(&key) {
            return lists.clone();
        }
        let mut lists = Vec::new();
        self.collect_lists(language, name, 0, &mut lists);
        let lists: Rc<[_]> = lists.into();
        self.lists.insert(key, lists.clone());
        lists
    }

    fn collect_lists(
        &mut self,
        language: usize,
        name: &str,
        depth: usize,
        lists: &mut Vec<ListName>,
    ) {
        let own = self.language(language);
        let Some(list) = own.lists.get(name) else {
            return;
        };
        let entry = (language, name.to_owned());
        if depth > MAX_LIST_DEPTH || lists.contains(&entry) {
            return;
        }
        lists.push(entry);
        for include in &list.includes {
            if let Some(other) = self.find_language(language, &include.language) {
                self.collect_lists(other, &include.context, depth + 1, lists);
            }
        }
    }

    fn first_match<'r>(
        &self,
        rules: &'r Rules,
        cursor: Cursor<'_>,
    ) -> Result<Option<(&'r Entry, Match)>, String> {
        self.spend(1);
        let mut column = None;
        let Cursor {
            line,
            position,
            first_non_space,
        } = cursor;
        let Some(first) = line[position..].chars().next() else {
            return Ok(None);
        };
        let candidates = rules.candidates(first);
        for index in candidates.iter() {
            let entry = &rules.entries[*index];
            let rule = &entry.rule;
            self.spend(1);
            if self.steps.get() > self.most_steps {
                return Err(TOO_LONG.into());
            }
            if rule.first_non_space && position != first_non_space
                || rule.column.is_some_and(|wanted| {
                    *column.get_or_insert_with(|| {
                        self.spend(position / 8);
                        line[..position].chars().count()
                    }) != wanted
                })
            {
                continue;
            }
            if let Some(matched) = self.matches(entry, line, position)? {
                return Ok(Some((entry, matched)));
            }
            if self.fault.borrow().is_some() {
                break;
            }
        }
        Ok(None)
    }

    /// Whether the list of a keyword rule has a word.
    fn has_keyword(&self, language: usize, list: &str, word: &str, ignore_case: bool) -> bool {
        let lists = self.lists.get(&(language, list.to_owned()));
        lists.is_some_and(|lists| {
            lists.iter().any(|(language, list)| {
                let list: Option<&List> = self.origins[*language].language.lists.get(list);
                list.is_some_and(|list| list.contains(word, ignore_case))
            })
        })
    }

    fn matches(&self, entry: &Entry, line: &str, position: usize) -> Result<Option<Match>, String> {
        let rest = &line[position..];
        let previous = line[..position].chars().next_back();
        let language = &self.origins[entry.language].language;
        let delimiters = entry.rule.delimiters(language);
        let first = rest.chars().next();
        let captures: &[Option<String>] = self
            .stack
            .last()
            .map_or(&[], |(_, captures)| captures.as_slice());
        let captured = |group: usize| captures.get(group).filter(|_| group > 0)?.as_deref();
        let digits = |text: &str, radix: u32| {
            text.bytes()
                .take_while(|byte| char::from(*byte).is_digit(radix))
                .count()
        };
        let is_one_of = |set: &dyn Fn(char) -> bool| {
            first.filter(|first| set(*first)).map_or(0, char::len_utf8)
        };
        let length = match &entry.rule.matcher {
            Matcher::Char(character) => is_one_of(&|first| first == *character),
            Matcher::DynamicChar(group) => {
                let wanted = captured(*group).and_then(|text| text.chars().next());
                is_one_of(&|first| Some(first) == wanted)
            }
            Matcher::TwoChars(one, two) => rest
                .strip_prefix(*one)
                .filter(|rest| rest.starts_with(*two))
                .map_or(0, |_| one.len_utf8() + two.len_utf8()),
            Matcher::AnyChar(set) => is_one_of(&|first| set.contains(first)),
            Matcher::String { text, ignore_case } => {
                prefix_length(rest, text, *ignore_case).unwrap_or(0)
            }
            Matcher::Word { text, ignore_case } => {
                let length = prefix_length(rest, text, *ignore_case).unwrap_or(0);
                let word = &rest[..length];
                let starts =
                    delimiters.delimit(previous) || delimiters.delimit(word.chars().next());
                let ends = delimiters.delimit(rest[length..].chars().next())
                    || delimiters.delimit(word.chars().next_back());
                if starts && ends { length } else { 0 }
            }
            Matcher::DynamicString { text, ignore_case } => fill(text, &captured)
                .and_then(|text| {
                    self.spend(text.len() / 8);
                    prefix_length(rest, &text, *ignore_case)
                })
                .unwrap_or(0),
            Matcher::Regex(expression) => {
                let Some(pattern) = expression.pattern() else {
                    self.report(format!("Error compiling regex {}", expression.source));
                    return Ok(None);
                };
                if pattern.searches_line()
                    && self
                        .exhausted
                        .borrow()
                        .contains(&std::ptr::from_ref(pattern))
                {
                    return Ok(None);
                }
                let mut steps = self.steps.get();
                let found =
                    pattern.match_start(rest, previous, captures, &mut steps, self.most_steps);
                self.steps.set(steps);
                let found = found.map_err(|_| TOO_LONG.to_owned())?;
                if found.is_none() && pattern.searches_line() {
                    self.exhausted.borrow_mut().insert(pattern);
                }
                return Ok(found.filter(|found| found.length > 0).map(|found| Match {
                    length: found.length,
                    groups: found.groups,
                }));
            }
            Matcher::Rules(target, _) => {
                if let Move::Elsewhere(target) = target {
                    self.report(format!(
                        "IncludeRules in {} requires undefined context {}##{}",
                        language.name,
                        target.context,
                        self.owner(entry.language, target)
                    ));
                }
                0
            }
            Matcher::Keyword { list, ignore_case } => {
                if !language.lists.contains_key(list) {
                    self.report(format!("Keyword with unresolved list {list:?}"));
                    return Ok(None);
                }
                if !delimiters.delimit(previous) {
                    return Ok(None);
                }
                let end = rest
                    .find(|character| delimiters.contains(character))
                    .unwrap_or(rest.len());
                self.spend(end / 8);
                let ignore_case = ignore_case.unwrap_or(language.ignores_keyword_case);
                if self.has_keyword(entry.language, list, &rest[..end], ignore_case) {
                    end
                } else {
                    0
                }
            }
            Matcher::Int | Matcher::Float | Matcher::Octal | Matcher::Hexadecimal
                if !delimiters.delimit(previous) =>
            {
                0
            }
            Matcher::Int => digits(rest, 10),
            Matcher::Float => float_length(rest).unwrap_or(0),
            Matcher::Octal => match digits(rest, 8) {
                length if length > 1 && rest.starts_with('0') => length,
                _ => 0,
            },
            Matcher::Hexadecimal => {
                let tail = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X"));
                match tail.map_or(0, |tail| digits(tail, 16)) {
                    0 => 0,
                    length => length + 2,
                }
            }
            Matcher::CharEscape => escape_length(rest),
            Matcher::CharLiteral => char_literal_length(rest).unwrap_or(0),
            Matcher::Range(open, close) => {
                let inner = rest.strip_prefix(*open).unwrap_or_default();
                let end = inner.find(*close);
                self.spend(end.unwrap_or(inner.len()) / 8);
                end.map_or(0, |end| open.len_utf8() + end + close.len_utf8())
            }
            Matcher::LineContinue(character) => {
                is_one_of(&|first| first == *character && first.len_utf8() == rest.len())
            }
            Matcher::Spaces => rest
                .bytes()
                .take_while(|byte| matches!(byte, b'\t'..=b'\r' | b' '))
                .count(),
            Matcher::Identifier => rest
                .bytes()
                .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                .count(),
        };
        self.spend(length / 8);
        Ok((length > 0).then_some(Match {
            length,
            groups: Vec::new(),
        }))
    }
}

impl Rules {
    fn new(entries: Vec<Entry>) -> Self {
        Self {
            entries,
            lexer: None,
            by_first: RefCell::new(vec![None; 129]),
        }
    }

    /// The rules that can match text which begins with this character.
    fn candidates(&self, first: char) -> Rc<[usize]> {
        let index = if first.is_ascii() {
            first as usize
        } else {
            128
        };
        let mut by_first = self.by_first.borrow_mut();
        by_first[index]
            .get_or_insert_with(|| {
                (0..self.entries.len())
                    .filter(|entry| self.entries[*entry].first.contains(first))
                    .collect()
            })
            .clone()
    }
}

/// The length of the text that is taken at once when no rule matches: a word
/// that begins with an ASCII letter or digit, spaces, or one character.
fn plain_length(text: &str) -> usize {
    if text.starts_with(' ') {
        text.len() - text.trim_start_matches(' ').len()
    } else if text.starts_with(|character: char| character.is_ascii_alphanumeric()) {
        text.find(|character: char| !is_alphanumeric(character))
            .unwrap_or(text.len())
    } else {
        text.chars().next().map_or(1, char::len_utf8)
    }
}

/// Put captured text in the place of `%1` to `%9`. `None` means that there is
/// no such text.
fn fill<'c>(text: &str, captured: &dyn Fn(usize) -> Option<&'c str>) -> Option<String> {
    let mut output = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        let group = characters.peek().and_then(|digit| digit.to_digit(10));
        match group {
            Some(group) if character == '%' => {
                characters.next();
                output.push_str(captured(group as usize)?);
            }
            _ => output.push(character),
        }
    }
    Some(output)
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

/// The length of a character in single quotes, as C writes it.
fn char_literal_length(text: &str) -> Option<usize> {
    let inner = text.strip_prefix('\'')?;
    let length = match escape_length(inner) {
        0 => inner
            .chars()
            .next()
            .filter(|character| character.is_ascii() && !matches!(character, '\'' | '\\'))
            .map(char::len_utf8)?,
        length => length,
    };
    inner[length..].starts_with('\'').then_some(length + 2)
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
        Some('0') => 1 + count(tail, 8, 16),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Token, TokenKind, parse_custom_syntax, tokenize};
    use super::{
        CommentMarks, MAX_LINE_BYTES, MAX_STEPS, tokenize_bundled, tokenize_custom_definitions,
    };
    use crate::linear_time::assert_linear;
    use std::time::Duration;

    fn text(tokens: &[Token]) -> String {
        tokens.iter().map(|token| token.text.as_str()).collect()
    }

    fn kind_of(language: &str, source: &str, part: &str) -> TokenKind {
        let tokens = tokenize(language, source).unwrap().unwrap();
        assert_eq!(text(&tokens), source);
        let token = tokens.iter().find(|token| token.text.contains(part));
        token.unwrap_or_else(|| panic!("{part:?}: {tokens:?}")).kind
    }

    /// Counted in steps, because the time of a repeated search is hidden by the limit.
    #[test]
    fn a_long_comment_is_searched_once() {
        for (open, unit) in [
            ("--- @param ", "-"),
            ("--- @param ", ".-"),
            ("--- @param ", "\u{e9}"),
            ("--- @defgroup ", "+"),
            ("--- ", "@param -"),
        ] {
            let steps = |length: usize| {
                let line = format!("{open}{}", unit.repeat(length / unit.len()));
                assert!(line.len() < MAX_LINE_BYTES);
                let mut marks = CommentMarks::new(line.len());
                let tokens = marks.tokens("doxygenlua", &line);
                assert_eq!(text(&tokens), line);
                marks.steps
            };
            let (short, long) = (steps(3_000), steps(48_000));
            assert!(long <= short * 17, "{open}{unit}: {short} and {long}");
        }
    }

    // Expected kinds were observed with pinned Pandoc 3.14.
    #[test]
    fn a_match_without_groups_keeps_those_of_the_context() {
        // `\\U` matches a pattern whose groups are all in other alternatives.
        assert_eq!(kind_of("perl", "s/a/\\U$1/g; 23;", "23"), TokenKind::Number);
    }

    #[test]
    fn borrowed_rules_leave_or_forget_the_context_as_the_reference_does() {
        let block = |language: &str, code: &str| format!("```{language}\n{code}\n```\nx");
        for (language, code, end) in [
            ("php", "$a;", TokenKind::Information),
            ("php", "$a.5;", TokenKind::Information),
            ("php", "1.5;", TokenKind::String),
            ("php", "$a ?> b", TokenKind::Information),
            ("rst", "``a`` [1]_ *b*", TokenKind::Information),
            ("rst", "a_", TokenKind::Number),
            ("rst", ".. note:: a", TokenKind::Number),
        ] {
            let source = block(language, code);
            let tokens = tokenize("markdown", &source).unwrap().unwrap();
            assert_eq!(text(&tokens), source);
            let close = tokens.iter().rfind(|token| token.text.contains("```"));
            assert_eq!(close.unwrap().kind, end, "{source:?}: {tokens:?}");
        }
    }

    fn moved(context: &str, source: &str) -> Vec<Token> {
        let definition = format!(
            r##"<language name="Moves" section="Markup" extensions="">
<highlighting><contexts><context name="Top" attribute="T" lineEndContext="#stay">
<DetectChar attribute="M" context="{context}" char="@"/>
</context></contexts><itemDatas>
<itemData name="T" defStyleNum="dsNormal"/><itemData name="M" defStyleNum="dsAnnotation"/>
</itemDatas></highlighting></language>"##
        );
        let definition = parse_custom_syntax(&definition, "moves.xml").unwrap();
        let tokens = tokenize_custom_definitions(&[definition], "moves", source);
        let tokens = tokens.unwrap().unwrap();
        assert_eq!(text(&tokens), source);
        tokens
    }

    #[test]
    fn rules_for_the_start_of_a_line_do_not_count_after_a_move_in_it() {
        for (context, source, part, kind) in [
            ("##PHP/PHP", "@<?php if", "<?php", TokenKind::Keyword),
            ("##PHP/PHP", "@ <?php if", "<", TokenKind::Operator),
            ("##MediaWiki", "@== a ==", "==", TokenKind::Normal),
            ("##MediaWiki", "@\n== a ==", "==", TokenKind::Attribute),
            (
                "##Debian Control",
                "@Package: a",
                "Package",
                TokenKind::Normal,
            ),
            (
                "##Debian Control",
                "@Depends: a",
                "Depends",
                TokenKind::Keyword,
            ),
            ("##.desktop", "@#a", "#a", TokenKind::Type),
            ("##.desktop", "@\n#a", "#a", TokenKind::Comment),
            ("##C", "@#if 0", "#", TokenKind::Normal),
            ("##reStructuredText", "@.. a", "..", TokenKind::Normal),
        ] {
            let tokens = moved(context, source);
            let token = tokens.iter().find(|token| token.text.contains(part));
            assert_eq!(token.unwrap().kind, kind, "{source:?}: {tokens:?}");
        }
    }

    #[test]
    fn a_move_by_name_leads_into_a_comment_or_string_of_a_left_out_language() {
        for (context, source, part, kind) in [
            ("Normal##C", "@ int", "int", TokenKind::Type),
            ("Commentar 1##C", "@ a \\\nb\nc", "b", TokenKind::Comment),
            ("Commentar 1##C", "@ a\nb", "b", TokenKind::Normal),
            ("Commentar 2##C", "@ a\nb */ c", "b", TokenKind::Comment),
            ("Commentar 2##C", "@ a\nb */ c", "c", TokenKind::Normal),
            ("String##IDL", "@ a\\\nb\nc", "b", TokenKind::Normal),
            ("String##IDL", "@ a\\\nb\nc", "c", TokenKind::String),
            ("nosuch##C", "@ int", "int", TokenKind::Normal),
        ] {
            let tokens = moved(context, source);
            let token = tokens.iter().find(|token| token.text.contains(part));
            assert_eq!(token.unwrap().kind, kind, "{source:?}: {tokens:?}");
        }
    }

    #[test]
    fn moves_to_left_out_languages_take_linear_time() {
        for (context, open, unit) in [
            ("##PHP/PHP", "", "@?>"),
            ("##.desktop", " ", "@[a]"),
            ("Commentar 2##C", "", "@*/"),
            ("String##C#", "", "@\""),
        ] {
            assert_linear(context, 60_000, Duration::from_secs(5), |size| {
                moved(
                    context,
                    &format!("{open}{}", unit.repeat(size / unit.len())),
                );
            });
        }
    }

    #[test]
    fn a_borrowed_mark_is_found_at_the_end_of_the_first_window() {
        let role = ":variable:`HIGH_TIDE_LEVEL`";
        for before in 200..260 {
            let source = format!("#[[.rst:\n{} {role}\n#]]", "a".repeat(before));
            assert_eq!(kind_of("cmake", &source, "variable"), TokenKind::Keyword);
        }
    }

    #[test]
    fn code_in_jira_that_reaches_a_limit_keeps_its_text() {
        let long = "a ".repeat(MAX_LINE_BYTES);
        for name in ["java", "lua", "php", "yaml"] {
            let source = format!("{{code:{name}}}\n{long}\n{{code}} *tide*\n{{code}}low{{code}}");
            let tokens = tokenize("jira", &source).unwrap().unwrap();
            assert_eq!(text(&tokens), source, "{name}");
        }
    }

    #[test]
    fn code_beyond_a_limit_of_a_definition_goes_to_the_lexer() {
        for language in ["bash", "cmake", "java", "json", "latex", "perl", "python"] {
            let source = "a ".repeat(40_000);
            let result = tokenize_bundled(language, &source, MAX_STEPS);
            assert!(matches!(result, Some(Err(_))));
            let tokens = tokenize(language, &source).unwrap().unwrap();
            assert_eq!(text(&tokens), source, "{language}");
        }
    }

    #[test]
    fn short_code_with_endless_ways_to_match_goes_to_the_lexer_soon() {
        for end in ["", "}"] {
            let source = format!("echo {{{}{end}", "{a}".repeat(25));
            let most_steps = super::super::MIN_STEPS_BEFORE_LEXER;
            assert!(most_steps <= MAX_STEPS / 100);
            let result = tokenize_bundled("bash", &source, most_steps);
            assert!(matches!(result, Some(Err(_))), "{source}");
            assert_eq!(kind_of("bash", &source, "echo"), TokenKind::BuiltIn);
        }
        // With the steps that a definition gets elsewhere, so many blocks would
        // take longer than any test may.
        assert_linear("bash: braces", 200, Duration::from_secs(60), |size| {
            for _ in 0..size {
                kind_of("bash", &format!("echo {{{}", "{a}".repeat(25)), "echo");
            }
        });
    }

    #[test]
    fn a_borrowed_lexer_sees_what_follows_a_word() {
        for before in (200..260).chain(480..520) {
            let source = format!("```r\n{}f(level = 1)\n```\n", " ".repeat(before));
            assert_eq!(
                kind_of("markdown", &source, "level"),
                kind_of("markdown", "```r\nf(level = 1)\n```\n", "level"),
                "{before}"
            );
        }
    }

    #[test]
    fn borrowed_rules_take_linear_time() {
        for (open, unit) in [
            ("```php\n", "?> a\n"),
            ("```php\n", "$a = 1;\n"),
            ("```php\n\"", "{$a} "),
            ("```rst\n", "a_ *b* "),
            ("```rst\n", ":a:`b` ``c`` "),
        ] {
            let name = format!("{open:?} and {unit:?}");
            assert_linear(&name, 1_000, Duration::from_secs(10), |size| {
                let source = format!("{open}{}", unit.repeat(size));
                let tokens = tokenize("markdown", &source).unwrap().unwrap();
                assert_eq!(text(&tokens), source);
            });
        }
    }
}
