//! Inline text: words, punctuation, quotes, groups and inline commands.
use super::builder::{
    Case, Inlines, attributes, change_case, class, extract_spaces, quoted, string, typewriter,
};
use super::names;
use super::parser::{Parsed, Parser, Quote, Scope};
use super::tokens::{Kind, Token};
use folio_core::model::{Attr, Inline, Target};

type Wrap = fn(Vec<Inline>) -> Inline;

/// Marks the place of a `\footnotemark` until its text is known.
pub(super) const FOOTNOTE_MARK: &str = "folioforge-footnotemark";

const SIMPLE_COMMANDS: &[&str] = &[
    "BooleanFalse",
    "BooleanTrue",
    "MakeLowercase",
    "MakeTextLowercase",
    "MakeTextUppercase",
    "MakeTitlecase",
    "MakeUppercase",
    "Verb",
    "alert",
    "bgroup",
    "bibstring",
    "colorbox",
    "dimeval",
    "enquote",
    "ensuremath",
    "expandafter",
    "footnote",
    "fpeval",
    "inteval",
    "skipeval",
    "footnotemark",
    "footnotetext",
    "foreignlanguage",
    "foreignquote",
    "href",
    "hyperlink",
    "hyperref",
    "hypertarget",
    "hyphenquote",
    "ifdim",
    "ifstrequal",
    "iftoggle",
    "includegraphics",
    "includesvg",
    "lowercase",
    "lstinline",
    "mintinline",
    "mkbibbrackets",
    "newif",
    "newline",
    "newtoggle",
    "nhttfamily",
    "nohyphens",
    "nolinkurl",
    "pandocbounded",
    "ps",
    "rm",
    "texorpdfstring",
    "textcolor",
    "textnhtt",
    "texttt",
    "thanks",
    "today",
    "togglefalse",
    "toggletrue",
    "tt",
    "ttfamily",
    "uppercase",
    "url",
    "verb",
    "xspace",
];

fn font_command(name: &str) -> Option<Wrap> {
    Some(match name {
        "emph" | "textit" | "textsl" => Inline::Emph,
        "textbf" => Inline::Strong,
        "textsc" => Inline::SmallCaps,
        "textsuperscript" => Inline::Superscript,
        "textsubscript" => Inline::Subscript,
        "underline" | "uline" | "ul" => Inline::Underline,
        "sout" | "st" => Inline::Strikeout,
        "hl" => |inlines| Inline::Span(class("mark"), inlines),
        "textsf" => |inlines| Inline::Span(class("sans-serif"), inlines),
        "textrm" => |inlines| Inline::Span(class("roman"), inlines),
        "textup" => |inlines| Inline::Span(class("upright"), inlines),
        "textmd" => |inlines| Inline::Span(class("medium"), inlines),
        "textnormal" => |inlines| Inline::Span(class("nodecor"), inlines),
        "NoCaseChange" => |inlines| Inline::Span(class("nocasechange"), inlines),
        "mkbibbold" => |inlines| Inline::Span(Attr::empty(), vec![Inline::Strong(inlines)]),
        _ => return None,
    })
}

fn font_declaration(name: &str) -> Option<Wrap> {
    Some(match name {
        "em" | "it" | "itshape" | "sl" | "slshape" => Inline::Emph,
        "bf" | "bfseries" => Inline::Strong,
        "scshape" => Inline::SmallCaps,
        _ => return None,
    })
}

impl Parser<'_> {
    /// Inlines up to something that ends them, which is not consumed.
    /// Returns the number of elements read.
    pub(super) fn inlines(&mut self, out: &mut Inlines) -> Parsed<usize> {
        let mut count = 0;
        while self
            .attempt(|parser| parser.inline(out))?
            .unwrap_or_default()
        {
            count += 1;
        }
        Ok(count)
    }

    /// Parse one inline element. Returns false where inline text ends.
    fn inline(&mut self, out: &mut Inlines) -> Parsed<bool> {
        let Some(token) = self.peek()? else {
            return Ok(false);
        };
        match token.kind {
            Kind::Space => {
                self.next_raw()?;
                out.push(Inline::Space);
            }
            Kind::Comment => {
                self.next_raw()?;
            }
            Kind::Newline => {
                let position = self.save();
                if !self.skip_spaces()? || self.peek()?.is_none() {
                    self.restore(position);
                    return Ok(false);
                }
                out.push(Inline::SoftBreak);
            }
            Kind::Word => {
                self.next_raw()?;
                out.text(token.text(&self.text));
            }
            Kind::Parameter(_) | Kind::NestedParameter(_) => return self.unexpected(),
            Kind::Symbol => return self.symbol(token, out),
            Kind::Control => {
                let name = self.name(token).to_owned();
                return self.command(&name, out);
            }
        }
        Ok(true)
    }

    fn symbol(&mut self, token: Token, out: &mut Inlines) -> Parsed<bool> {
        let ch = token.text(&self.text).chars().next().unwrap_or(' ');
        match ch {
            '{' => {
                let place = self.reading_place();
                let noted = self.mistakes.len();
                let inlines = self.group();
                if inlines.is_err() && self.notes_skipped {
                    self.failed_group = Some((place, self.take_skipped(noted)));
                }
                let inlines = inlines?;
                if !inlines.is_empty() {
                    out.push(Inline::Span(Attr::empty(), inlines));
                }
                return Ok(true);
            }
            '}' => return Ok(false),
            '$' => {
                let math = self.dollar_math()?;
                out.push(math);
                return Ok(true);
            }
            '|' if self.extensions.literate_haskell => {
                let code = self.attempt(|parser| {
                    parser.next_raw()?;
                    parser.verbatim_until(None, '|', true)
                })?;
                if let Some(code) = code {
                    out.push(Inline::Code(class("haskell"), code));
                    return Ok(true);
                }
            }
            '`' | '\'' | '“' | '”' | '‘' | '’' => return self.quote(ch, out),
            '&' => self.note_ampersand(),
            _ => {}
        }
        self.next_raw()?;
        match ch {
            '~' => out.text("\u{a0}"),
            '-' if !self.scope.typewriter => {
                let mut dashes = 1;
                while dashes < 3 && self.accept('-')? {
                    dashes += 1;
                }
                out.text(["-", "–", "—"][dashes - 1]);
            }
            _ => out.push(string(ch)),
        }
        Ok(true)
    }

    fn quote(&mut self, ch: char, out: &mut Inlines) -> Parsed<bool> {
        let position = self.save();
        self.next_raw()?;
        if self.scope.typewriter {
            out.push(string(ch));
            return Ok(true);
        }
        match ch {
            '\'' | '”' | '’' => {
                let double = ch == '”' || ch == '\'' && self.peek_is('\'')?;
                let word_follows = self.peek()?.is_some_and(|token| {
                    token
                        .text(&self.text)
                        .starts_with(|ch: char| ch.is_alphabetic())
                });
                let closes = match self.scope.quote {
                    Some(Quote::Double) => double,
                    Some(Quote::Single) => ch != '”' && !word_follows,
                    None => false,
                };
                if closes {
                    self.restore(position);
                    return Ok(false);
                }
                if double && ch == '\'' {
                    self.next_raw()?;
                }
                out.text(if double { "”" } else { "’" });
                Ok(true)
            }
            _ => {
                let double = ch == '“' || ch == '`' && self.accept('`')?;
                let start = self.input.peek().map_or(usize::MAX, Token::start);
                if self.extensions.smart
                    && self.depth < super::MAX_NESTING / 2
                    && !self.hopeless_quotes.contains(&(start, self.scope.cell))
                {
                    let scope = Scope {
                        quote: Some(if double { Quote::Double } else { Quote::Single }),
                        ..self.scope
                    };
                    let inlines = self.attempt(|parser| {
                        let mut inner = Inlines::default();
                        parser.scoped(scope, |parser| parser.inlines(&mut inner))?;
                        parser.close_quote(double)?;
                        Ok(inner.0)
                    })?;
                    if let Some(inlines) = inlines {
                        out.push(quoted(double, inlines));
                        return Ok(true);
                    }
                    self.hopeless_quotes.insert((start, self.scope.cell));
                }
                out.text(match (ch, double, self.extensions.smart) {
                    ('`', true, false) => "``",
                    ('`', false, false) => "`",
                    (_, true, _) => "“",
                    (_, false, _) => "‘",
                });
                Ok(true)
            }
        }
    }

    fn close_quote(&mut self, double: bool) -> Parsed<()> {
        if double {
            if self.accept('”')? {
                return Ok(());
            }
            self.expect('\'')?;
            self.expect('\'')
        } else if self.accept('’')? {
            Ok(())
        } else {
            self.expect('\'')
        }
    }

    /// The inlines of a group.
    pub(super) fn group(&mut self) -> Parsed<Vec<Inline>> {
        self.open_group()?;
        self.rest_of_braced_group()
    }

    fn rest_of_braced_group(&mut self) -> Parsed<Vec<Inline>> {
        let doubled = self.peek_is('{')? || self.peek_mark("bgroup")?;
        let scope = Scope {
            marked: self.mixes_marks,
            grouped: true,
            ..self.group_scope()
        };
        self.with_local_macros(|parser| {
            let mut inner = Inlines::default();
            let count = parser.scoped(scope, |parser| parser.inlines(&mut inner))?;
            let doubled = doubled && count == 1;
            parser.close_group()?;
            // Doubled braces count as one pair.
            Ok(match inner.0.as_mut_slice() {
                [Inline::Span(attr, children)] if doubled && *attr == Attr::empty() => {
                    std::mem::take(children)
                }
                _ => inner.0,
            })
        })
    }

    /// Inline text up to the end of the group that `\bgroup` started.
    fn rest_of_marked_group(&mut self) -> Parsed<Vec<Inline>> {
        if self.mixes_marks {
            return self.rest_of_braced_group();
        }
        let scope = Scope {
            marked: true,
            ..self.group_scope()
        };
        self.with_local_macros(|parser| {
            let mut inner = Inlines::default();
            parser.scoped(scope, |parser| parser.inlines(&mut inner))?;
            if parser.accept_name("egroup")? {
                Ok(inner.0)
            } else {
                parser.unexpected()
            }
        })
    }

    /// The argument of a command: a group, or else a single token.
    pub(super) fn argument(&mut self) -> Parsed<Vec<Inline>> {
        self.skip_spaces()?;
        match self.peek()? {
            None => self.unexpected(),
            Some(token) if token.is(&self.text, '{') => self.group(),
            Some(_) if self.peek_mark("bgroup")? => {
                if let Some(inlines) = self.attempt(Self::group)? {
                    return Ok(inlines);
                }
                // Without an end it is a command by itself.
                let position = self.save();
                self.next_raw()?;
                let place = self.reading_place();
                self.hopeless_groups.insert(place);
                self.restore(position);
                let mut out = Inlines::default();
                self.command("bgroup", &mut out)?;
                Ok(out.0)
            }
            Some(token) if token.kind == Kind::Control => {
                let mut out = Inlines::default();
                let name = self.name(token).to_owned();
                if self.nested(|parser| parser.command(&name, &mut out))? {
                    Ok(out.0)
                } else {
                    self.unexpected()
                }
            }
            Some(token) if token.is(&self.text, '$') => Ok(vec![self.dollar_math()?]),
            Some(token) if token.is(&self.text, '}') || token.kind == Kind::Newline => {
                self.unexpected()
            }
            Some(_) => {
                let token = self.single_token()?;
                Ok(vec![string(token.text(&self.text))])
            }
        }
    }

    /// The inlines of a `[...]` option, if there is one.
    pub(super) fn option(&mut self) -> Parsed<Option<Vec<Inline>>> {
        match self.option_tokens()? {
            Some(tokens) => self.inlines_of(tokens).map(Some),
            None => Ok(None),
        }
    }

    fn rest_of_group(&mut self) -> Parsed<Vec<Inline>> {
        let mut out = Inlines::default();
        let scope = Scope {
            quote: None,
            // Deep inside other groups it ends at `\egroup` all the same, so that
            // the text can be read.
            marked: self.scope.marked && !self.passes_marks(),
            ..self.scope
        };
        self.scoped(scope, |parser| parser.inlines(&mut out))?;
        Ok(out.0)
    }

    /// Whether a declaration here goes on past `\egroup`.
    fn passes_marks(&self) -> bool {
        self.depth < super::MAX_NESTING / 2
    }

    /// Skip an overlay specification such as `<1->`.
    pub(super) fn skip_overlay(&mut self) -> Parsed<()> {
        self.attempt(|parser| {
            parser.skip_spaces()?;
            parser.expect('<')?;
            parser.verbatim_until(None, '>', false)
        })?;
        Ok(())
    }

    fn accent(&mut self, name: &str, mark: char, out: &mut Inlines) -> Parsed<()> {
        let empty = |text: &str| match text {
            "'" | "`" | "^" | "~" => text.to_owned(),
            _ => mark.to_string(),
        };
        let argument = self.attempt(Self::argument)?;
        let Some(mut argument) = argument else {
            out.text(&empty(name));
            return Ok(());
        };
        match argument.first_mut() {
            None => out.text(&empty(name)),
            Some(Inline::Str(text)) => {
                *text = super::accents::accented(text, mark);
                out.append(argument);
            }
            Some(_) => out.append(argument),
        }
        Ok(())
    }

    /// One command inside inline text. Returns false if it ends the text.
    pub(super) fn command(&mut self, name: &str, out: &mut Inlines) -> Parsed<bool> {
        self.met_marks |= name == "egroup";
        match name {
            "egroup" if self.scope.marked => return Ok(false),
            // For Pandoc a group after it is its argument, whose text is lost.
            "egroup" if !self.extensions.raw_tex && !self.marks_take_groups => {
                self.recall_first_reading();
                if let Some(token) = self.next_raw()? {
                    self.skip(token.text(&self.text).to_owned(), Some(token));
                }
                return Ok(true);
            }
            "end" | "and" => return Ok(false),
            "\\" if self.scope.cell => return Ok(false),
            "begin" => {
                let math = self.math_environment()?;
                let found = math.is_some();
                if let Some(math) = math {
                    out.push(math);
                }
                return Ok(found);
            }
            _ => {}
        }
        if names::is_block(name) {
            return Ok(false);
        }
        if super::macros::is_definition(name) {
            let ((), source) = self.recorded(Self::definition)?;
            if !self.extensions.macros {
                out.push(Inline::RawInline("latex".to_owned(), source));
            }
            return Ok(true);
        }
        if name == "long" {
            self.recall_first_reading();
            if let Some(token) = self.next_raw()? {
                self.skip(token.text(&self.text).to_owned(), Some(token));
            }
            return Ok(true);
        }
        if let Some(mark) = names::accent(name) {
            self.next_raw()?;
            self.accent(name, mark, out)?;
            return Ok(true);
        }
        if let Some(text) = names::symbol(name) {
            self.next_raw()?;
            out.text(text);
            return Ok(true);
        }
        if let Some(wrap) = font_command(name) {
            self.next_raw()?;
            let inlines = self.argument()?;
            let keeps_spaces = matches!(
                name,
                "underline" | "uline" | "ul" | "textnormal" | "NoCaseChange" | "mkbibbold"
            );
            if keeps_spaces {
                out.push(wrap(inlines));
            } else {
                out.append(extract_spaces(wrap, inlines));
            }
            return Ok(true);
        }
        // A declaration goes on past `\egroup`, so the group has no end. To say so
        // here keeps the text after it from being read once for each group, but
        // a `}` can end it where the marks are the same.
        if self.scope.marked
            && !self.mixes_marks
            && self.passes_marks()
            && (font_declaration(name).is_some() || matches!(name, "tt" | "ttfamily"))
        {
            return self.unexpected();
        }
        if let Some(wrap) = font_declaration(name) {
            self.next_raw()?;
            let inlines = self.rest_of_group()?;
            out.append(extract_spaces(wrap, inlines));
            return Ok(true);
        }
        if let Some(form) = names::acronym(name) {
            self.next_raw()?;
            self.accept('*')?;
            let label = self.group_text()?;
            let shown = if form.starts_with("plural") {
                format!("{label}s")
            } else {
                label.clone()
            };
            out.push(Inline::Span(
                attributes(&[("acronym-label", &label), ("acronym-form", form)]),
                vec![string(shown)],
            ));
            return Ok(true);
        }
        if let Some(cited) = self.citation(name)? {
            if !matches!(&cited, Inline::Str(text) if text.is_empty()) {
                out.push(cited);
            }
            return Ok(true);
        }
        if let Some(quantity) = self.quantity(name)? {
            out.append(quantity);
            return Ok(true);
        }
        if self.link_command(name, out)? {
            return Ok(true);
        }
        if let Some(done) = self.attempt_simple_command(name, out)? {
            return Ok(done);
        }
        self.unknown_command(name, out)?;
        Ok(true)
    }

    /// Whether an inline command has a reading of its own.
    pub(super) fn is_known_inline(&self, name: &str) -> bool {
        names::accent(name).is_some()
            || names::symbol(name).is_some()
            || names::acronym(name).is_some()
            || font_command(name).is_some()
            || font_declaration(name).is_some()
            || super::citations::is_citation(name)
            || super::units::is_quantity(name)
            || SIMPLE_COMMANDS.contains(&name)
            || name
                .strip_prefix("text")
                .is_some_and(|language| names::polyglossia_language(language, &[]).is_some())
            || value_test(name).is_some()
            || is_ignored(name)
            || !name.starts_with(|ch: char| ch.is_ascii_alphabetic())
    }

    /// Commands with their own reading. `None` means the name is unknown.
    fn attempt_simple_command(&mut self, name: &str, out: &mut Inlines) -> Parsed<Option<bool>> {
        let position = self.save();
        self.recall_first_reading();
        self.next_raw()?;
        if self.simple_command(name, out)? {
            return Ok(Some(true));
        }
        self.restore(position);
        Ok(None)
    }

    fn simple_command(&mut self, name: &str, out: &mut Inlines) -> Parsed<bool> {
        match name {
            "%" | "&" | "#" | "$" | "_" | "{" | "}" => out.text(name),
            " " | "\n" => {
                if name == " " {
                    self.skip_spaces()?;
                }
                out.text("\u{a0}");
            }
            "," => out.text("\u{2006}"),
            "-" => out.text("\u{ad}"),
            "/" | "@" | "xspace" | "rm" | "BooleanTrue" | "BooleanFalse" => {}
            "expandafter" => {
                self.expand_after()?;
            }
            "\\" => {
                self.option_tokens()?;
                self.skip_white()?;
                out.push(Inline::LineBreak);
            }
            "newline" => out.push(Inline::LineBreak),
            "(" | "[" => {
                let math = self.delimited_math(name == "[")?;
                out.push(math);
            }
            "ensuremath" => {
                let tokens = self.group_tokens()?;
                out.push(self.math(false, &tokens));
            }
            "today" => out.push(string(super::date::today())),
            "ps" => {
                out.text("PS.");
                out.push(Inline::Space);
            }
            "tt" | "ttfamily" => {
                let inner = self.rest_of_group()?;
                out.append(typewriter(inner));
            }
            "texttt" | "textnhtt" | "nhttfamily" => {
                let scope = Scope {
                    typewriter: true,
                    ..self.scope
                };
                let inner = self.scoped(scope, Self::argument)?;
                out.append(typewriter(inner));
            }
            "mbox" | "hbox" if !self.extensions.raw_tex && self.peek_is('{')? => {
                let mut inlines = self.group()?;
                super::finish::unbreakable(&mut inlines);
                out.append(inlines);
            }
            "vbox" if !self.extensions.raw_tex && self.peek_is('{')? => {
                let inlines = self.group()?;
                out.append(inlines);
            }
            "nohyphens" | "pandocbounded" if self.peek_is('{')? => {
                let inlines = self.group()?;
                out.append(inlines);
            }
            "textcolor" | "colorbox" => {
                let attr = self.color(name)?;
                let place = self.reading_place();
                if self.colored_blocks.contains_key(&place) {
                    return self.unexpected();
                }
                let noted = self.mistakes.len();
                let mut notes = Vec::new();
                let inlines = self.attempt(|parser| {
                    let inlines = parser.argument();
                    if inlines.is_err() {
                        notes = parser.take_skipped(noted);
                    }
                    inlines
                })?;
                let Some(inlines) = inlines else {
                    self.colored_blocks.insert(place, notes);
                    return self.unexpected();
                };
                out.push(Inline::Span(attr, inlines));
            }
            "alert" => {
                self.skip_overlay()?;
                self.option_tokens()?;
                let inlines = self.argument()?;
                out.push(Inline::Span(class("alert"), inlines));
            }
            "mkbibbrackets" => {
                let mut inner = Inlines::default();
                inner.text("[");
                inner.append(self.argument()?);
                inner.text("]");
                out.push(Inline::Span(Attr::empty(), inner.0));
            }
            "bibstring" => {
                let text = self.group_text()?;
                out.push(Inline::Span(
                    attributes(&[("bibstring", &text)]),
                    vec![string(text)],
                ));
            }
            "enquote" => {
                let single = self.accept('*')?;
                self.option_tokens()?;
                self.enquote(!single, out)?;
            }
            "foreignquote" | "hyphenquote" => {
                let language = self.group_text()?;
                let position = out.0.len();
                self.enquote(true, out)?;
                if name == "foreignquote"
                    && let Some(tag) = names::babel_language(&language)
                    && let Some(Inline::Quoted(_, children)) = out.0.get_mut(position)
                {
                    let inner = std::mem::take(children);
                    children.push(Inline::Span(attributes(&[("lang", tag)]), inner));
                }
            }
            "MakeUppercase" | "MakeTextUppercase" | "uppercase" | "MakeLowercase"
            | "MakeTextLowercase" | "lowercase" | "MakeTitlecase" => {
                let case = if name == "MakeTitlecase" {
                    Case::Title
                } else if name.to_ascii_lowercase().contains("upper") {
                    Case::Upper
                } else {
                    Case::Lower
                };
                if name.starts_with("Make") {
                    self.option_tokens()?;
                }
                let mut inlines = self.argument()?;
                change_case(&mut inlines, case);
                out.append(inlines);
            }
            "lettrine" if !self.extensions.raw_tex => {
                self.option_tokens()?;
                let initial = self.argument()?;
                let rest = self.argument()?;
                out.append(extract_spaces(
                    |inlines| Inline::Span(class("lettrine"), inlines),
                    initial,
                ));
                out.push(Inline::SmallCaps(rest));
            }
            "footnote" | "thanks" => {
                self.option_tokens()?;
                let outer = self.float.label.take();
                let mut blocks = self.block_argument()?;
                let label = std::mem::replace(&mut self.float.label, outer);
                if name == "footnote" {
                    self.counters.footnotes += 1;
                    if let Some(label) = label {
                        self.labels
                            .push((label, self.counters.footnotes.to_string()));
                    }
                }
                out.push(Inline::Note(std::mem::take(&mut blocks)));
            }
            "footnotemark" => {
                let number = match self.option_text()? {
                    Some(number) => number,
                    None => {
                        self.counters.footnotes += 1;
                        self.counters.footnotes.to_string()
                    }
                };
                out.push(Inline::RawInline(FOOTNOTE_MARK.to_owned(), number));
            }
            "footnotetext" => {
                let number = self
                    .option_text()?
                    .unwrap_or_else(|| self.counters.footnotes.max(1).to_string());
                let blocks = self.block_argument()?;
                self.footnote_texts.insert(number, blocks);
            }
            "verb" => {
                self.accept('*')?;
                let code = self.delimited_code()?;
                out.push(Inline::Code(Attr::empty(), code));
            }
            "Verb"
                if let Some(code) = self.attempt(|parser| {
                    parser.accept('*')?;
                    parser.delimited_code()
                })? =>
            {
                out.push(Inline::Code(Attr::empty(), code));
            }
            "Verb" | "lstinline" => {
                self.accept('*')?;
                let options = self.option_pairs()?;
                let code = if name == "lstinline" {
                    self.skip_spaces()?;
                    self.listing_code()?
                } else {
                    self.delimited_code()?
                };
                let classes = options
                    .iter()
                    .filter(|(key, _)| key == "language")
                    .map(|(_, language)| names::listings_class(language))
                    .collect();
                out.push(Inline::Code(
                    Attr {
                        classes,
                        ..Attr::empty()
                    },
                    code,
                ));
            }
            "mintinline" => {
                self.accept('*')?;
                self.option_tokens()?;
                let language = self.group_text()?;
                let code = self.listing_code()?;
                out.push(Inline::Code(class(&language), code));
            }
            "foreignlanguage" => {
                self.option_tokens()?;
                let language = self.group_text()?;
                let inlines = self.argument()?;
                match names::babel_language(&language) {
                    Some(tag) => out.push(Inline::Span(attributes(&[("lang", tag)]), inlines)),
                    None => out.append(inlines),
                }
            }
            "texorpdfstring" => {
                let inlines = self.argument()?;
                self.argument()?;
                out.append(inlines);
            }
            "newtoggle" | "toggletrue" | "togglefalse" => {
                let toggle = self.group_text()?;
                self.toggles.insert(toggle, name == "toggletrue");
            }
            "iftoggle" => {
                let toggle = self.group_text()?;
                if let Some(value) = self.toggles.get(&toggle).copied() {
                    self.choose(value)?;
                } else {
                    self.group_tokens()?;
                    self.group_tokens()?;
                }
            }
            "ifstrequal" => {
                let same = self.group_text()? == self.group_text()?;
                self.choose(same)?;
            }
            "newif" => {
                let switch = self.peek_raw().map(|token| self.name(token).to_owned());
                self.next_raw()?;
                if let Some(switch) = switch.as_deref().and_then(|name| name.strip_prefix("if")) {
                    self.switches.insert(switch.to_owned(), false);
                }
            }
            "bgroup" => {
                let mark = self.last_token;
                self.met_marks = true;
                let place = self.reading_place();
                let inlines = if self.hopeless_groups.contains(&place) {
                    None
                } else {
                    let noted = self.mistakes.len();
                    let mut notes = Vec::new();
                    let group = self.attempt(|parser| {
                        let group = parser.rest_of_marked_group();
                        if group.is_err() {
                            notes = parser.take_skipped(noted);
                        }
                        group
                    })?;
                    // Pandoc says what is in it before it finds no end.
                    self.keep_notes(notes);
                    group
                };
                if inlines.is_none() {
                    self.hopeless_groups.insert(place);
                    // Then what is around it finds no end either.
                    if self.mixes_marks && self.scope.grouped {
                        return self.unexpected();
                    }
                }
                match inlines {
                    Some(inlines) if inlines.is_empty() => {}
                    Some(inlines) => out.push(Inline::Span(Attr::empty(), inlines)),
                    None => {
                        let ((), groups) = self.recorded_tokens(Self::groups_of_mark)?;
                        let tokens: Vec<_> = mark.into_iter().chain(groups).collect();
                        let source = self.source(&tokens);
                        if self.extensions.raw_tex {
                            out.push(Inline::RawInline("latex".to_owned(), source));
                        } else {
                            self.skip(source, tokens.last().copied());
                        }
                    }
                }
            }
            _ if value_test(name).is_some() => {
                let (kind, form) = value_test(name).unwrap_or_default();
                let value = self.group_text()?;
                let holds = match kind {
                    "Value" => value.trim_end() != "\\NoValue",
                    "NoValue" => value.trim_end() == "\\NoValue",
                    "Boolean" => value == "\\BooleanTrue",
                    _ => value.is_empty(),
                };
                if form == "TF" {
                    self.choose(holds)?;
                } else {
                    let branch = self.group_tokens()?;
                    if holds == (form == "T") {
                        self.input.push(branch);
                    }
                }
            }
            "dimeval" | "fpeval" | "inteval" | "skipeval" => {
                let text = self.group_text()?;
                out.text(&text);
            }
            "ifdim" => {
                let mut source = "\\ifdim".to_owned();
                loop {
                    let Some(token) = self.next_raw()? else {
                        return self.unexpected();
                    };
                    source.push_str(token.text(&self.text));
                    if self.name(token) == "fi" {
                        break;
                    }
                }
                let source = source.trim_end().to_owned();
                out.push(Inline::RawInline("latex".to_owned(), source));
            }
            "input" | "expandableinput" if !self.extensions.raw_tex => {
                self.include_file("input")?;
            }
            _ => {
                if let Some(language) = name.strip_prefix("text")
                    && names::polyglossia_language(language, &[]).is_some()
                {
                    let options = self.option_pairs()?;
                    let tag = names::polyglossia_language(language, &options);
                    let inlines = self.argument()?;
                    out.push(Inline::Span(
                        attributes(&[("lang", tag.unwrap_or_default())]),
                        inlines,
                    ));
                    return Ok(true);
                }
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The attributes for the color of `\textcolor` or `\colorbox`.
    pub(super) fn color(&mut self, name: &str) -> Parsed<Attr> {
        self.option_tokens()?;
        let color = self.group_text()?;
        let property = if name == "textcolor" {
            "color"
        } else {
            "background-color"
        };
        Ok(attributes(&[("style", &format!("{property}: {color}"))]))
    }

    fn enquote(&mut self, double: bool, out: &mut Inlines) -> Parsed<()> {
        self.skip_spaces()?;
        let depth = self.enquote_depth;
        self.enquote_depth += 1;
        let inlines = self.group();
        self.enquote_depth = depth;
        out.push(quoted(double && depth.is_multiple_of(2), inlines?));
        Ok(())
    }

    /// Continue with the first or the second of two arguments.
    fn choose(&mut self, first: bool) -> Parsed<()> {
        let yes = self.group_tokens()?;
        let no = self.group_tokens()?;
        self.input.push(if first { yes } else { no });
        Ok(())
    }

    /// `{code}` or `|code|` with any delimiter, as written.
    /// Code between delimiters or in braces that may run over lines.
    fn listing_code(&mut self) -> Parsed<String> {
        Ok(self.code_until_delimiter(true)?.replace('\n', " "))
    }

    pub(super) fn delimited_code(&mut self) -> Parsed<String> {
        self.code_until_delimiter(false)
    }

    fn code_until_delimiter(&mut self, across_lines: bool) -> Parsed<String> {
        let Some(token) = self.peek_raw() else {
            return self.unexpected();
        };
        if token.is(&self.text, '{') {
            return self.verbatim_group();
        }
        if token.kind != Kind::Symbol {
            return self.unexpected();
        }
        self.next_raw()?;
        let delimiter = token.text(&self.text).chars().next().unwrap_or('|');
        self.verbatim_until(None, delimiter, across_lines)
    }

    /// The text of a `{...}` group holding a URL: `%` is not a comment, user
    /// macros are expanded and escaped characters are unescaped.
    pub(super) fn url_group(&mut self) -> Parsed<String> {
        let written = self.verbatim_group()?;
        let written = match written.split_once("%\n") {
            Some((first, rest)) => format!("{first}{}", rest.trim_start()),
            None => written,
        };
        if !written.contains('\\') {
            return Ok(written.trim().to_owned());
        }
        let tokens = self.synthesize(&written);
        let scope = self.group_scope();
        let mut url = String::new();
        self.parse_tokens(tokens, scope, |parser| {
            while let Some(token) = parser.next()? {
                match parser.name(token) {
                    name @ ("%" | "#" | "&" | "_" | "$" | "{" | "}" | "~" | "\\") => {
                        url.push_str(name);
                    }
                    _ => url.push_str(token.text(&parser.text)),
                }
            }
            Ok(())
        })?;
        Ok(url.trim().to_owned())
    }

    fn link_command(&mut self, name: &str, out: &mut Inlines) -> Parsed<bool> {
        let link = |attr, inlines, url| {
            Inline::Link(
                attr,
                inlines,
                Target {
                    url,
                    title: String::new(),
                },
            )
        };
        let reference = match name {
            "ref" | "vref" => "ref",
            "eqref" => "eqref",
            "autoref" | "cref" => "ref+label",
            "Cref" => "ref+Label",
            _ => "",
        };
        if !reference.is_empty() {
            if self.extensions.raw_tex {
                return Ok(false);
            }
            self.next_raw()?;
            self.accept('*')?;
            let label = self.group_text()?;
            out.push(link(
                attributes(&[("reference-type", reference), ("reference", &label)]),
                vec![string(format!("[{label}]"))],
                format!("#{label}"),
            ));
            return Ok(true);
        }
        if name == "label" && self.extensions.raw_tex && !self.in_figure {
            return Ok(false);
        }
        if !matches!(
            name,
            "url"
                | "nolinkurl"
                | "href"
                | "hyperref"
                | "hyperlink"
                | "hypertarget"
                | "label"
                | "includegraphics"
                | "includesvg"
        ) {
            return Ok(false);
        }
        self.next_raw()?;
        match name {
            "url" => {
                let url = self.url_group()?;
                let mut shown = vec![string(url.clone())];
                if self.scope.typewriter {
                    shown = typewriter(shown);
                }
                out.push(link(class("uri"), shown, url));
            }
            "nolinkurl" => {
                let url = self.url_group()?;
                out.push(Inline::Code(Attr::empty(), url));
            }
            "href" => {
                self.option_tokens()?;
                let url = self.url_group()?;
                let inlines = self.argument()?;
                out.push(link(Attr::empty(), inlines, url));
            }
            "hyperref" => {
                let Some(label) = self.option_text()? else {
                    return self.unexpected();
                };
                let inlines = self.argument()?;
                out.push(link(Attr::empty(), inlines, format!("#{label}")));
            }
            "hyperlink" => {
                let label = self.group_text()?;
                let inlines = self.argument()?;
                out.push(link(Attr::empty(), inlines, format!("#{label}")));
            }
            "hypertarget" => {
                let identifier = self.group_text()?;
                let inlines = self.argument()?;
                out.push(Inline::Span(
                    Attr {
                        identifier,
                        ..Attr::empty()
                    },
                    inlines,
                ));
            }
            "label" => {
                let label = self.group_text()?;
                out.push(label_span(&label));
                self.float.label = Some(label);
            }
            _ => {
                let image = self.graphics()?;
                out.push(image);
            }
        }
        Ok(true)
    }

    fn graphics(&mut self) -> Parsed<Inline> {
        self.accept('*')?;
        let options = self.option_pairs()?;
        let target = self.url_group()?;
        let target = target.trim_matches('"').to_owned();
        let mut attr = Attr::empty();
        let mut alternative = vec![string("image")];
        for (key, value) in options {
            match key.as_str() {
                "width" | "height" => attr.key_values.push((key, relative_length(&value))),
                "alt" => alternative = vec![string(value)],
                _ => {}
            }
        }
        Ok(Inline::Image(
            attr,
            alternative,
            Target {
                url: target,
                title: String::new(),
            },
        ))
    }

    /// Skip a command without a meaning in the document model, or keep its
    /// source with `raw_tex`.
    fn unknown_command(&mut self, name: &str, out: &mut Inlines) -> Parsed<()> {
        self.recall_first_reading();
        let ((), tokens) = self.recorded_tokens(|parser| parser.skip_command(name))?;
        let source = self.source(&tokens);
        if self.extensions.raw_tex && !is_ignored(name) {
            out.push(Inline::RawInline("latex".to_owned(), source));
        } else {
            self.skip(source, tokens.last().copied());
        }
        Ok(())
    }

    /// Consume a control sequence with its arguments, or with the number or
    /// length assigned to it.
    pub(super) fn skip_command(&mut self, name: &str) -> Parsed<()> {
        self.next_raw()?;
        self.skip_arguments(name)
    }

    /// Consume what `\bgroup` without a partner takes with it.
    pub(super) fn groups_of_mark(&mut self) -> Parsed<()> {
        if self.marks_take_groups {
            self.skip_arguments("bgroup")?;
        }
        Ok(())
    }

    fn skip_arguments(&mut self, name: &str) -> Parsed<()> {
        if names::is_switch(name) {
            return Ok(());
        }
        if name == "write" {
            // The stream number may bring the group with it.
            self.skip_length()?;
            if self.after_brace {
                return Ok(());
            }
            if !self.peek_is('{')? {
                return self.unexpected();
            }
        }
        if self.accept('*')? {
            // Blanks after the star are not part of the command's source.
            let recording = std::mem::take(&mut self.recording);
            self.skip_blanks()?;
            self.recording = recording;
        }
        let mut options = false;
        while self.peek_is('[')? && self.option_tokens()?.is_some() {
            options = true;
        }
        if options {
            let after = self.save();
            self.skip_spaces()?;
            if !self.peek_is('{')? {
                self.restore(after);
            }
        }
        let mut groups = 0usize;
        while self.peek_is('{')? {
            self.group_tokens()?;
            groups += 1;
        }
        if groups == 0 && options {
            self.skip_blanks()?;
        } else if groups == 0 {
            self.skip_length()?;
            if matches!(name, "hskip" | "vskip" | "mskip") {
                for word in ["plus", "minus"] {
                    self.attempt(|parser| {
                        parser.skip_spaces()?;
                        let token = parser.next_raw()?;
                        if token.is_none_or(|token| token.text(&parser.text) != word) {
                            return parser.unexpected();
                        }
                        parser.skip_spaces()?;
                        if parser.skip_length()? {
                            Ok(())
                        } else {
                            parser.unexpected()
                        }
                    })?;
                }
            }
        }
        Ok(())
    }

    /// Consume `=`, a number and a unit where TeX would read an assignment.
    /// Returns whether there is one.
    fn skip_length(&mut self) -> Parsed<bool> {
        let found = self.attempt(|parser| {
            parser.skip_spaces()?;
            parser.accept('=')?;
            parser.accept('-')?;
            let mut length = String::new();
            while let Some(token) = parser.peek_raw() {
                let text = token.text(&parser.text);
                let is_point = text == ".";
                if token.kind != Kind::Word && !is_point {
                    break;
                }
                let has_unit = length.ends_with(|ch: char| ch.is_ascii_alphabetic());
                if is_point && !has_unit && length.contains('.') {
                    break;
                }
                length.push_str(text);
                let before = parser.save();
                parser.next_raw()?;
                // A point that no digit or unit follows ends the sentence.
                if is_point && parser.peek_raw().is_none_or(|next| next.kind != Kind::Word) {
                    parser.restore(before);
                    length.pop();
                    break;
                }
                if is_point && has_unit {
                    if length.contains(|ch: char| ch.is_ascii_digit()) {
                        // More of the word follows, so it is no length.
                        return parser.miss("expected a length");
                    }
                    parser.restore(before);
                    length.pop();
                    break;
                }
            }
            let number = length.trim_end_matches(|ch: char| ch.is_ascii_alphabetic());
            let unit = &length[number.len()..];
            let valid = !number.is_empty()
                && number.chars().all(|ch| ch.is_ascii_digit() || ch == '.')
                && matches!(
                    unit,
                    "" | "px"
                        | "pt"
                        | "pc"
                        | "in"
                        | "bp"
                        | "cm"
                        | "mm"
                        | "dd"
                        | "cc"
                        | "sp"
                        | "ex"
                        | "em"
                        | "mu"
                );
            if !valid {
                return parser.miss("expected a length");
            }
            Ok(())
        })?;
        while found.is_some() && self.peek_is('{')? {
            self.group_tokens()?;
        }
        Ok(found.is_some())
    }
}

/// Split the name of a test such as `\IfBooleanTF`.
fn value_test(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("If")?;
    let kind = ["Value", "NoValue", "Boolean", "Blank"]
        .into_iter()
        .find(|kind| rest.starts_with(kind))?;
    let form = &rest[kind.len()..];
    matches!(form, "TF" | "T" | "F").then_some((kind, form))
}

/// Commands that never leave a trace, even with `raw_tex`.
fn is_ignored(name: &str) -> bool {
    matches!(name, "graphicspath")
}

pub(super) fn label_span(label: &str) -> Inline {
    let mut attr = attributes(&[("label", label)]);
    label.clone_into(&mut attr.identifier);
    Inline::Span(attr, Vec::new())
}

/// A fraction of the text width as a percentage; other lengths unchanged.
fn relative_length(length: &str) -> String {
    for unit in ["\\textwidth", "\\linewidth", "\\textheight"] {
        if let Some(number) = length.strip_suffix(unit)
            && number.starts_with(|ch: char| ch.is_ascii_digit())
            && let Ok(number) = number.trim().parse::<f64>()
        {
            return format!(
                "{}%",
                crate::latex::engine::short_decimal(number * 100.0, 5)
            );
        }
    }
    length.to_owned()
}
