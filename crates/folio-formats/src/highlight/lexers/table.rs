//! One lexer for many languages, each described by a table: contexts with
//! rules in the order in which they are tried. The tables were written from
//! the tokens that pinned Pandoc 3.14 gives to code, one behavior at a time.
use super::{Lexer, TokenKind};
use regex_automata::{
    Anchored, Input,
    meta::Regex,
    util::{captures::Captures, primitives::PatternID},
};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// How far one pattern looks ahead, which keeps long lines linear.
const NEARBY: usize = 1024;
/// Moves between contexts at one position before a character is taken.
const MAX_IDLE_MOVES: usize = 32;
const MAX_DEPTH: usize = 256;

/// Where to go on after a rule or at the end of a line.
#[derive(Clone, Copy)]
pub(super) enum Go {
    Stay,
    /// Leave this many contexts.
    Leave(usize),
    Enter(&'static str),
    /// Leave the context for another one.
    Swap(&'static str),
}

#[derive(Clone, Copy)]
enum Matcher {
    /// A pattern, tried where the last token ended. Its first group, if it has
    /// one, is the token, and the rest must only follow.
    Pattern(&'static str),
    /// A pattern that counts only where nothing but white space comes before it
    /// on the line.
    First(&'static str),
    /// A pattern that counts only at the start of a line or after white space or
    /// a separator.
    Separate(&'static str),
    /// Whole words, separated by white space here.
    Words(&'static str),
    /// The rules of another context.
    Include(&'static str),
    /// Text of another language, whose length the first function tells.
    Embed(fn(&str) -> usize, fn(&mut Lexer<'_>)),
    /// Text of another language that finds its end itself, where the first function
    /// tells that it starts.
    Lend(fn(&str) -> bool, fn(&mut Lexer<'_>)),
}

#[derive(Clone, Copy)]
pub(super) struct Rule {
    matcher: Matcher,
    kind: TokenKind,
    go: Go,
    /// The line end after this token does not leave the context.
    joins_lines: bool,
    /// The rule only moves to another context.
    is_look: bool,
    /// The rules of a language that borrows this one do not count in the token.
    is_whole: bool,
}

pub(super) const fn rule(pattern: &'static str, kind: TokenKind) -> Rule {
    Rule {
        matcher: Matcher::Pattern(pattern),
        kind,
        go: Go::Stay,
        joins_lines: false,
        is_look: false,
        is_whole: false,
    }
}

pub(super) const fn first(pattern: &'static str, kind: TokenKind) -> Rule {
    Rule {
        matcher: Matcher::First(pattern),
        ..rule("", kind)
    }
}

pub(super) const fn separate(pattern: &'static str, kind: TokenKind) -> Rule {
    Rule {
        matcher: Matcher::Separate(pattern),
        ..rule("", kind)
    }
}

pub(super) const fn words(kind: TokenKind, list: &'static str) -> Rule {
    Rule {
        matcher: Matcher::Words(list),
        ..rule("", kind)
    }
}

pub(super) const fn include(context: &'static str) -> Rule {
    Rule {
        matcher: Matcher::Include(context),
        ..rule("", TokenKind::Normal)
    }
}

pub(super) const fn embed(length: fn(&str) -> usize, run: fn(&mut Lexer<'_>)) -> Rule {
    Rule {
        matcher: Matcher::Embed(length, run),
        ..rule("", TokenKind::Normal)
    }
}

pub(super) const fn lend(starts: fn(&str) -> bool, run: fn(&mut Lexer<'_>)) -> Rule {
    Rule {
        matcher: Matcher::Lend(starts, run),
        ..rule("", TokenKind::Normal)
    }
}

/// Go elsewhere, without a token, where a pattern matches.
pub(super) const fn look(pattern: &'static str, go: Go) -> Rule {
    Rule {
        go,
        is_look: true,
        ..rule(pattern, TokenKind::Normal)
    }
}

impl Rule {
    pub(super) const fn whole(self) -> Self {
        Self {
            is_whole: true,
            ..self
        }
    }

    pub(super) const fn joins_lines(self) -> Self {
        Self {
            joins_lines: true,
            ..self
        }
    }

    pub(super) const fn go(self, go: Go) -> Self {
        Self { go, ..self }
    }

    pub(super) const fn enter(self, context: &'static str) -> Self {
        self.go(Go::Enter(context))
    }

    pub(super) const fn swap(self, context: &'static str) -> Self {
        self.go(Go::Swap(context))
    }

    pub(super) const fn leave(self) -> Self {
        self.go(Go::Leave(1))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Context {
    name: &'static str,
    /// The kind of text that no rule matches.
    kind: TokenKind,
    rules: &'static [Rule],
    line_end: Go,
    /// Where to go when no rule matches.
    otherwise: Option<Go>,
    /// The text is a comment, in which some words stand out.
    is_comment: bool,
}

pub(super) const fn context(
    name: &'static str,
    kind: TokenKind,
    rules: &'static [Rule],
) -> Context {
    Context {
        name,
        kind,
        rules,
        line_end: Go::Stay,
        otherwise: None,
        is_comment: false,
    }
}

/// A comment from its start to the end of the line.
pub(super) const fn line_comment(name: &'static str) -> Context {
    Context {
        is_comment: true,
        ..context(name, TokenKind::Comment, &[]).line_end(Go::Leave(1))
    }
}

/// Text that is no comment but has the marks of one.
pub(super) const fn remarks(
    name: &'static str,
    kind: TokenKind,
    rules: &'static [Rule],
) -> Context {
    Context {
        is_comment: true,
        ..context(name, kind, rules)
    }
}

/// A comment up to the rule that leaves it.
pub(super) const fn block_comment(name: &'static str, rules: &'static [Rule]) -> Context {
    Context {
        is_comment: true,
        ..context(name, TokenKind::Comment, rules)
    }
}

impl Context {
    pub(super) const fn rules(self, rules: &'static [Rule]) -> Self {
        Self { rules, ..self }
    }

    pub(super) const fn line_end(self, line_end: Go) -> Self {
        Self { line_end, ..self }
    }

    pub(super) const fn otherwise(self, go: Go) -> Self {
        Self {
            otherwise: Some(go),
            ..self
        }
    }
}

/// A language: its contexts, of which the first one is where code starts.
pub(super) struct Grammar {
    contexts: &'static [Context],
    /// Characters that part words, besides white space.
    separators: &'static str,
    ignores_case: bool,
    compiled: OnceLock<Vec<CompiledContext>>,
}

/// What parts words in most languages, besides white space.
pub(super) const SEPARATORS: &str = "!%&()*+,-./:;<=>?[\\]^{|}~";

impl Grammar {
    pub(super) const fn new(contexts: &'static [Context]) -> Self {
        Self {
            contexts,
            separators: SEPARATORS,
            ignores_case: false,
            compiled: OnceLock::new(),
        }
    }

    pub(super) const fn separators(mut self, separators: &'static str) -> Self {
        self.separators = separators;
        self
    }

    pub(super) const fn ignores_case(mut self) -> Self {
        self.ignores_case = true;
        self
    }
}

struct CompiledContext {
    steps: Vec<Step>,
}

/// Where on a line patterns count.
#[derive(Clone, Copy, PartialEq)]
enum PatternPlace {
    Anywhere,
    First,
    Separate,
}

/// Rules that are tried together.
enum Step {
    Patterns {
        regex: Regex,
        rules: Vec<(Move, bool)>,
        place: PatternPlace,
    },
    Words {
        list: HashMap<String, Move>,
    },
    Embed(fn(&str) -> usize, fn(&mut Lexer<'_>), Move),
    Lend(fn(&str) -> bool, fn(&mut Lexer<'_>), Move),
}

#[derive(Clone, Copy)]
struct Move {
    kind: TokenKind,
    go: Target,
    joins_lines: bool,
    is_look: bool,
    is_whole: bool,
}

#[derive(Clone, Copy)]
enum Target {
    Stay,
    Leave(usize),
    Enter(usize),
    Swap(usize),
}

impl Grammar {
    fn is_separator(&self, character: char) -> bool {
        character.is_whitespace() || self.separators.contains(character)
    }

    fn index(&self, name: &str) -> usize {
        let index = self
            .contexts
            .iter()
            .position(|context| context.name == name);
        debug_assert!(index.is_some(), "no context {name}");
        index.unwrap_or(0)
    }

    fn target(&self, go: Go) -> Target {
        match go {
            Go::Stay => Target::Stay,
            Go::Leave(count) => Target::Leave(count),
            Go::Enter(name) => Target::Enter(self.index(name)),
            Go::Swap(name) => Target::Swap(self.index(name)),
        }
    }

    fn flatten(&self, context: usize, seen: &mut HashSet<usize>, rules: &mut Vec<Rule>) {
        if !seen.insert(context) {
            return;
        }
        for rule in self.contexts[context].rules {
            match rule.matcher {
                Matcher::Include(name) => self.flatten(self.index(name), seen, rules),
                _ => rules.push(*rule),
            }
        }
    }

    fn compile(&self, context: usize) -> CompiledContext {
        let mut rules = Vec::new();
        self.flatten(context, &mut HashSet::new(), &mut rules);
        let mut steps = Vec::new();
        let mut patterns: Vec<(&str, Move)> = Vec::new();
        let mut place = PatternPlace::Anywhere;
        for rule in rules {
            let step = Move {
                kind: rule.kind,
                go: self.target(rule.go),
                joins_lines: rule.joins_lines,
                is_look: rule.is_look,
                is_whole: rule.is_whole,
            };
            match rule.matcher {
                Matcher::Pattern(pattern)
                | Matcher::First(pattern)
                | Matcher::Separate(pattern) => {
                    let own_place = match rule.matcher {
                        Matcher::First(_) => PatternPlace::First,
                        Matcher::Separate(_) => PatternPlace::Separate,
                        _ => PatternPlace::Anywhere,
                    };
                    if place != own_place {
                        add_patterns(&mut steps, &mut patterns, place);
                    }
                    place = own_place;
                    patterns.push((pattern, step));
                }
                Matcher::Words(list) => {
                    add_patterns(&mut steps, &mut patterns, place);
                    let entries = list.split_whitespace().map(|word| {
                        let word = if self.ignores_case {
                            word.to_lowercase()
                        } else {
                            word.to_owned()
                        };
                        (word, step)
                    });
                    // Lists that follow each other are one step; the first counts.
                    if let Some(Step::Words { list }) = steps.last_mut() {
                        for (word, step) in entries {
                            list.entry(word).or_insert(step);
                        }
                    } else {
                        steps.push(Step::Words {
                            list: entries.collect(),
                        });
                    }
                }
                Matcher::Embed(length, run) => {
                    add_patterns(&mut steps, &mut patterns, place);
                    steps.push(Step::Embed(length, run, step));
                }
                Matcher::Lend(starts, run) => {
                    add_patterns(&mut steps, &mut patterns, place);
                    steps.push(Step::Lend(starts, run, step));
                }
                Matcher::Include(_) => {}
            }
        }
        add_patterns(&mut steps, &mut patterns, place);
        CompiledContext { steps }
    }

    fn compiled(&self) -> &[CompiledContext] {
        self.compiled.get_or_init(|| {
            (0..self.contexts.len())
                .map(|context| self.compile(context))
                .collect()
        })
    }
}

fn add_patterns(steps: &mut Vec<Step>, patterns: &mut Vec<(&str, Move)>, place: PatternPlace) {
    let patterns = std::mem::take(patterns);
    if patterns.is_empty() {
        return;
    }
    let sources = patterns
        .iter()
        .map(|(pattern, _)| *pattern)
        .collect::<Vec<_>>();
    let regex = Regex::new_many(&sources);
    debug_assert!(regex.is_ok(), "{sources:?}: {:?}", regex.err());
    if let Ok(regex) = regex {
        let rules = patterns
            .iter()
            .enumerate()
            .map(|(index, (_, step))| {
                let has_group = PatternID::new(index)
                    .is_ok_and(|pattern| regex.group_info().group_len(pattern) > 1);
                (*step, has_group)
            })
            .collect();
        steps.push(Step::Patterns {
            regex,
            rules,
            place,
        });
    }
}

pub(super) fn run(lexer: &mut Lexer<'_>, grammar: &Grammar) {
    let compiled = grammar.compiled();
    let mut stack = vec![0usize];
    // Where the string or comment begins that is open, and its place in the stack.
    let mut open: Option<(usize, usize)> = None;
    // The first line begins with the source, even if the lexer starts in it.
    let mut first_line = Some(0);
    while !lexer.rest().is_empty() {
        let line_start = first_line.take().unwrap_or(lexer.position);
        let line_end = lexer.position + lexer.line_length();
        let mut joins_lines = false;
        let mut idle_moves = 0;
        while lexer.position < line_end {
            let current = stack.last().copied().unwrap_or(0);
            let context = &grammar.contexts[current];
            let found = compiled[current]
                .steps
                .iter()
                .find_map(|step| find(step, lexer, grammar, line_start, line_end));
            if let Some(found) = found {
                let position = lexer.position;
                match found.run {
                    // It finds its end itself.
                    Some(run) if found.length == 0 => {
                        run(lexer);
                        lexer.enclose(position);
                    }
                    Some(run) => embedded(lexer, found.length, run),
                    None => lexer.take(found.step.kind, found.length),
                }
                if found.step.is_whole {
                    lexer.enclose(position);
                }
                apply(&mut stack, found.step.go);
                follow(lexer, grammar, &stack, &mut open, position);
                if lexer.position > position {
                    joins_lines = found.step.joins_lines;
                    idle_moves = 0;
                    continue;
                }
                idle_moves += 1;
                if idle_moves < MAX_IDLE_MOVES {
                    continue;
                }
            } else if let Some(go) = context.otherwise.filter(|_| idle_moves < MAX_IDLE_MOVES) {
                apply(&mut stack, grammar.target(go));
                follow(lexer, grammar, &stack, &mut open, lexer.position);
                idle_moves += 1;
                continue;
            }
            idle_moves = 0;
            joins_lines = false;
            if context.is_comment {
                lexer.comment_piece(context.kind, line_end);
            } else {
                lexer.take_char(context.kind);
            }
        }
        // An embedded language may have gone on to other lines.
        if lexer.position > line_end {
            continue;
        }
        if !joins_lines {
            for _ in 0..MAX_IDLE_MOVES {
                let current = stack.last().copied().unwrap_or(0);
                let go = grammar.contexts[current].line_end;
                apply(&mut stack, grammar.target(go));
                follow(lexer, grammar, &stack, &mut open, lexer.position);
                if !matches!(go, Go::Leave(_)) || stack.len() == 1 {
                    break;
                }
            }
        }
        lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
    }
    if let Some((start, _)) = open {
        lexer.enclose(start);
    }
}

/// Note where strings and comments begin and end after a move between contexts,
/// which a token from `start` on may have led to.
fn follow(
    lexer: &mut Lexer<'_>,
    grammar: &Grammar,
    stack: &[usize],
    open: &mut Option<(usize, usize)>,
    start: usize,
) {
    let is_text = |context: &usize| {
        let context = &grammar.contexts[*context];
        context.is_comment
            || matches!(
                context.kind,
                TokenKind::Comment
                    | TokenKind::String
                    | TokenKind::SpecialString
                    | TokenKind::VerbatimString
            )
    };
    if let Some((start, place)) = *open
        && !stack.get(place).is_some_and(is_text)
    {
        lexer.enclose(start);
        *open = None;
    }
    if open.is_none() && stack.len() > 1 && stack.last().is_some_and(is_text) {
        *open = Some((start, stack.len() - 1));
    }
}

fn embedded(lexer: &mut Lexer<'_>, length: usize, run: fn(&mut Lexer<'_>)) {
    let mut inner = lexer.inner(&lexer.rest()[..length]);
    run(&mut inner);
    for token in inner.tokens {
        super::super::push_token(&mut lexer.tokens, token.kind, &token.text);
    }
    let start = lexer.position;
    lexer.position += length;
    lexer.enclose(start);
}

fn apply(stack: &mut Vec<usize>, target: Target) {
    match target {
        Target::Stay => {}
        Target::Leave(count) => stack.truncate(stack.len().saturating_sub(count).max(1)),
        Target::Enter(context) if stack.len() < MAX_DEPTH => stack.push(context),
        Target::Enter(context) | Target::Swap(context) => {
            if stack.len() > 1 {
                stack.pop();
            }
            stack.push(context);
        }
    }
}

struct Found {
    step: Move,
    length: usize,
    run: Option<fn(&mut Lexer<'_>)>,
}

fn is_after_separator(lexer: &Lexer<'_>, grammar: &Grammar) -> bool {
    lexer
        .previous()
        .is_none_or(|previous| grammar.is_separator(previous))
}

fn find(
    step: &Step,
    lexer: &Lexer<'_>,
    grammar: &Grammar,
    line_start: usize,
    line_end: usize,
) -> Option<Found> {
    match step {
        Step::Patterns {
            regex,
            rules,
            place,
        } => {
            let counts_here = match place {
                PatternPlace::Anywhere => true,
                PatternPlace::First => lexer.at_line_start(),
                PatternPlace::Separate => is_after_separator(lexer, grammar),
            };
            if !counts_here {
                return None;
            }
            let line = &lexer.source[line_start..line_end];
            let start = lexer.position - line_start;
            let end = (start + NEARBY..line.len())
                .find(|end| line.is_char_boundary(*end))
                .unwrap_or(line.len());
            let input = Input::new(line).range(start..end).anchored(Anchored::Yes);
            let found = regex.search_half(&input)?;
            let (step, has_group) = rules[found.pattern().as_usize()];
            let length = if step.is_look {
                0
            } else if has_group {
                let mut captures: Captures = regex.create_captures();
                let input = input.anchored(Anchored::Pattern(found.pattern()));
                regex.search_captures(&input, &mut captures);
                captures.get_group(1).map_or(0, |group| group.end - start)
            } else {
                found.offset() - start
            };
            Some(Found {
                step,
                length,
                run: None,
            })
        }
        Step::Words { list } => {
            if !is_after_separator(lexer, grammar) {
                return None;
            }
            let length = lexer.span(|character| !grammar.is_separator(character));
            let word = &lexer.rest()[..length];
            let step = if grammar.ignores_case {
                list.get(&word.to_lowercase())
            } else {
                list.get(word)
            };
            step.filter(|_| length > 0).map(|step| Found {
                step: *step,
                length,
                run: None,
            })
        }
        Step::Embed(length, run, step) => {
            let length = length(lexer.rest());
            (length > 0).then_some(Found {
                step: *step,
                length,
                run: Some(*run),
            })
        }
        Step::Lend(starts, run, step) => starts(lexer.rest()).then_some(Found {
            step: *step,
            length: 0,
            run: Some(*run),
        }),
    }
}
