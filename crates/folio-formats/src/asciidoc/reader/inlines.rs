//! Inline markup: phrases, macros, references and text replacements.

use super::attributes::{Attributes, attribute_list, link_label, phrase_attributes};
use super::session::{Failure, Session, UNLABELED, UNLABELED_CODE, counter_request};
use crate::dokuwiki::builder::{Inlines, text};
use crate::layout::blocks::is_punctuation;
use crate::rst::walk_inlines;
use folio_core::model::{Attr, Block, Inline, MathType, QuoteType, Target};
use std::borrow::Cow;
use std::collections::HashMap;

const NARROW_DASH: &str = "\u{2009}\u{2014}\u{2009}";
/// `indexterm2` and `footnoteref` have the longest names.
const LONGEST_MACRO_NAME: usize = 11;
const LINK_SCHEMES: &[&str] = &["https:", "http:", "ftp:", "irc:", "mailto:"];

/// Parse the text of one paragraph-like unit or of a phrase in it.
pub(super) fn inlines(source: &str, session: &mut Session<'_>) -> Result<Vec<Inline>, Failure> {
    Ok(fragment(source.trim(), session)?.0)
}

fn fragment(source: &str, session: &mut Session<'_>) -> Result<Inlines, Failure> {
    session.enter()?;
    session.charge(source.len())?;
    let mut scanner = Scanner {
        source,
        position: 0,
        after_markup: false,
        pending_break: false,
        no_email_before: 0,
        last_marks: HashMap::new(),
        literal: String::new(),
        output: Inlines::default(),
        session,
    };
    scanner.run()?;
    let output = scanner.output;
    session.leave();
    Ok(output)
}

struct Scanner<'t, 's, 'c> {
    source: &'t str,
    position: usize,
    /// Markup rather than text came last, so a phrase may start here.
    after_markup: bool,
    /// A line ended where line endings count. It takes text to follow for
    /// the break to show.
    pending_break: bool,
    no_email_before: usize,
    /// Where each closing mark stands last, so that markup that nothing closes
    /// is not searched for from every place it could start.
    last_marks: HashMap<&'static str, Option<usize>>,
    literal: String,
    output: Inlines,
    session: &'s mut Session<'c>,
}

/// Something recognized at the current position, with the length it takes up.
type Match = Option<(Inlines, usize)>;

impl<'t> Scanner<'t, '_, '_> {
    fn rest(&self) -> &'t str {
        &self.source[self.position..]
    }

    fn previous(&self) -> Option<char> {
        self.source[..self.position].chars().next_back()
    }

    fn has_mark_ahead(&mut self, mark: &'static str) -> bool {
        let source = self.source;
        let last = self
            .last_marks
            .entry(mark)
            .or_insert_with(|| source.rfind(mark));
        last.is_some_and(|last| last >= self.position)
    }

    fn flush(&mut self) {
        if !self.literal.is_empty() {
            let literal = std::mem::take(&mut self.literal);
            self.output.append(Inlines::str(literal));
        }
    }

    fn emit(&mut self, inlines: Inlines, length: usize) {
        self.flush();
        self.pending_break = false;
        self.output.append(inlines);
        self.position += length;
        self.after_markup = true;
    }

    fn settle_break(&mut self) {
        if std::mem::take(&mut self.pending_break) {
            self.output.append(Inlines::one(Inline::LineBreak));
        }
    }

    fn write(&mut self, literal: &str, length: usize) {
        self.settle_break();
        self.literal.push_str(literal);
        self.position += length;
        self.after_markup = false;
    }

    fn run(&mut self) -> Result<(), Failure> {
        while let Some(first) = self.rest().chars().next() {
            self.step(first)?;
        }
        self.flush();
        Ok(())
    }

    fn step(&mut self, first: char) -> Result<(), Failure> {
        let rest = self.rest();
        if first.is_ascii_alphabetic()
            && let Some((inlines, length)) = self.named_macro(rest)?
        {
            self.emit(inlines, length);
            return Ok(());
        }
        if first.is_alphabetic()
            && let Some(length) = self.email(rest)
        {
            let address = &rest[..length];
            let (label, used) = match attribute_list(&rest[length..]) {
                Some((attributes, used)) if !attributes.style().is_empty() => {
                    (self.nested(attributes.style())?, used)
                }
                _ => (Inlines::str(address), 0),
            };
            let link = link(Attr::empty(), label, address);
            self.emit(link, length + used);
            return Ok(());
        }
        let found = match first {
            ' ' | '\t' | '\n' => {
                self.white_space(first, rest);
                return Ok(());
            }
            '*' | '_' | '`' | '#' | '^' | '~' | '+' | '"' | '\'' => {
                self.phrase(rest, &Attributes::default(), false)?
            }
            '[' => self.bracket(rest)?,
            '<' => self.angle(rest)?,
            '(' => self.index_term(rest, &Attributes::default())?,
            '{' => self.attribute_reference(rest)?,
            _ => None,
        };
        if let Some((inlines, length)) = found {
            self.emit(inlines, length);
            return Ok(());
        }
        self.plain(first, rest);
        Ok(())
    }

    /// The length of an e-mail address. Within one word the answer is the same
    /// for every place it could start, so a word is only looked at once.
    fn email(&mut self, rest: &str) -> Option<usize> {
        if self.position < self.no_email_before {
            return None;
        }
        let found = email_length(rest);
        if found.is_none() {
            let word = rest.find(|ch| !is_email_name(ch)).unwrap_or(rest.len());
            self.no_email_before = self.position + word;
        }
        found
    }

    fn white_space(&mut self, first: char, rest: &str) {
        if first == ' ' && rest.starts_with(" -- ") {
            self.write(NARROW_DASH, 4);
            return;
        }
        let markup = self.after_markup;
        if first == '\n' && self.session.hard_breaks {
            self.flush();
            self.pending_break = true;
            self.position += 1;
        } else {
            let space = if first == '\n' {
                Inline::SoftBreak
            } else {
                Inline::Space
            };
            self.settle_break();
            self.emit(Inlines::one(space), 1);
        }
        self.after_markup = markup;
    }

    /// Characters that stand for themselves or for a typographic replacement.
    fn plain(&mut self, first: char, rest: &str) {
        const REPLACEMENTS: &[(&str, &str)] = &[
            ("...", "\u{2026}"),
            ("(C)", "\u{a9}"),
            ("(R)", "\u{ae}"),
            ("(TM)", "\u{2122}"),
            ("->", "\u{2192}"),
            ("=>", "\u{21d2}"),
            ("<-", "\u{2190}"),
            ("<=", "\u{21d0}"),
            ("'", "\u{2019}"),
        ];
        if rest.starts_with("+\n") {
            self.emit(Inlines::one(Inline::LineBreak), 2);
            return;
        }
        if rest.starts_with("// ") {
            let length = rest.find('\n').map_or(rest.len(), |end| end + 1);
            self.position += length;
            return;
        }
        if first == '\\'
            && let Some(escaped) = rest[1..].chars().next()
            && (escaped.is_alphabetic() || is_punctuation(escaped))
        {
            self.pending_break = false;
            self.literal.push(escaped);
            self.position += 1 + escaped.len_utf8();
            self.after_markup = true;
            return;
        }
        if first == '-'
            && let Some(after) = rest.strip_prefix("--")
            && self.previous().is_some_and(char::is_alphanumeric)
            && after.starts_with(char::is_alphanumeric)
        {
            self.write("\u{2014}\u{200b}", 2);
            return;
        }
        if first == '&'
            && let Some((character, length)) = character_reference(rest)
        {
            self.pending_break = false;
            self.literal.push(character);
            self.position += length;
            return;
        }
        if rest.starts_with("--") || rest.starts_with("<--") {
            let length = if first == '<' { 3 } else { 2 };
            self.write(&rest[..length], length);
            return;
        }
        for (pattern, replacement) in REPLACEMENTS {
            if rest.starts_with(pattern) {
                self.write(replacement, pattern.len());
                return;
            }
        }
        self.settle_break();
        self.literal.push(first);
        self.position += first.len_utf8();
        self.after_markup = first == '+';
    }

    fn nested(&mut self, source: &str) -> Result<Inlines, Failure> {
        let hard_breaks = std::mem::take(&mut self.session.hard_breaks);
        let nested = inlines(source, self.session)?;
        self.session.hard_breaks = hard_breaks;
        Ok(Inlines(nested))
    }

    /// Formatted text at the start of `rest`, which follows any attributes.
    fn phrase(
        &mut self,
        rest: &str,
        attributes: &Attributes,
        attributed: bool,
    ) -> Result<Match, Failure> {
        let Some(mark) = rest.chars().next() else {
            return Ok(None);
        };
        let constrained = self.after_markup
            || self
                .previous()
                .is_none_or(|previous| previous.is_whitespace() || is_punctuation(previous));
        let (content, length): (Cow<'_, str>, usize) = match mark {
            '*' | '_' | '`' | '#' | '+' => {
                if let Some(content) = rest.strip_prefix("+++") {
                    return Ok(match content.split_once("+++") {
                        Some((raw, _)) if !raw.is_empty() => {
                            Some((self.session.raw_inlines(raw)?, raw.len() + 6))
                        }
                        _ => None,
                    });
                }
                match enclosed(rest, mark, constrained) {
                    Some(found) => found,
                    None => return Ok(None),
                }
            }
            '^' | '~' => match raised(rest, mark) {
                Some((content, length)) => (content.into(), length),
                None => return Ok(None),
            },
            '"' | '\'' => {
                let Some((content, length)) = enclosed(&rest[1..], '`', true)
                    .filter(|(_, length)| rest[1 + length..].starts_with(mark))
                else {
                    return Ok(None);
                };
                (content, length + 2)
            }
            _ => return Ok(None),
        };
        let content = if mark == '+' {
            self.plain_lines(&content)
        } else {
            self.nested(&content)?
        };
        let inner = content.0;
        let inline = match mark {
            '*' => Inline::Strong(inner),
            '_' => Inline::Emph(inner),
            '^' => Inline::Superscript(inner),
            '~' => Inline::Subscript(inner),
            '"' => Inline::Quoted(QuoteType::DoubleQuote, inner),
            '\'' => Inline::Quoted(QuoteType::SingleQuote, inner),
            '#' => {
                let mut attr = attributes.to_attr();
                let bare = !attributed || attributes.has_formatting();
                if bare && attr.classes.is_empty() {
                    attr.classes.push("mark".to_owned());
                }
                return Ok(Some((Inlines::one(Inline::Span(attr, inner)), length)));
            }
            '`' => return Ok(Some((monospace(inner, attributes), length))),
            _ => return Ok(Some((wrapped(Inlines(inner), attributes), length))),
        };
        Ok(Some((wrapped(Inlines::one(inline), attributes), length)))
    }

    fn plain_lines(&self, content: &str) -> Inlines {
        if !self.session.hard_breaks {
            return text(content);
        }
        let mut output = Inlines::default();
        for (index, line) in content.split('\n').enumerate() {
            if index > 0 {
                output.append(Inlines::one(Inline::LineBreak));
            }
            output.append(text(line));
        }
        output
    }

    fn bracket(&mut self, rest: &str) -> Result<Match, Failure> {
        let close = if rest.starts_with("[[[") {
            "]]]"
        } else if rest.starts_with("[[") {
            "]]"
        } else {
            "]"
        };
        if !self.has_mark_ahead(close) {
            return Ok(None);
        }
        if let Some(content) = rest.strip_prefix("[[") {
            let (body, length) = match content.strip_prefix('[') {
                Some(body) => match body.find("]]]") {
                    Some(end) => {
                        let after = &body[end + 3..];
                        let spaces = after.len() - after.trim_start_matches([' ', '\n']).len();
                        (&body[..end], end + 6 + spaces)
                    }
                    None => return Ok(None),
                },
                None => match content.find("]]") {
                    Some(end) => (&content[..end], end + 4),
                    None => return Ok(None),
                },
            };
            self.session.charge(length)?;
            let (identifier, label) = body.split_once(',').unwrap_or((body, ""));
            return Ok(Some((self.anchor(identifier, label)?, length)));
        }
        let Some((attributes, length)) = phrase_attributes(rest) else {
            self.session.charge(rest.len())?;
            return Ok(None);
        };
        self.session.charge(length)?;
        let after = &rest[length..];
        let found = if after.starts_with("((") {
            self.index_term(after, &attributes)?
        } else {
            self.phrase(after, &attributes, true)?
        };
        Ok(found.map(|(inlines, used)| (inlines, length + used)))
    }

    fn anchor(&mut self, identifier: &str, label: &str) -> Result<Inlines, Failure> {
        let label = self.nested(label)?;
        if self.session.naming {
            return Ok(label);
        }
        self.session.define_reference(identifier, label.0);
        Ok(Inlines::one(Inline::Span(
            Attr {
                identifier: identifier.to_owned(),
                ..Attr::empty()
            },
            Vec::new(),
        )))
    }

    fn angle(&mut self, rest: &str) -> Result<Match, Failure> {
        if let Some(content) = rest.strip_prefix("<<") {
            if !self.has_mark_ahead(">>") {
                return Ok(None);
            }
            let line = content.find('\n').map_or(content, |end| &content[..end]);
            self.session.charge(line.len())?;
            return match line.find(">>") {
                Some(end) => {
                    let (identifier, label) = match line[..end].split_once(',') {
                        Some((identifier, label)) => (identifier, Some(label)),
                        None => (&line[..end], None),
                    };
                    Ok(Some((self.reference(identifier, label)?, end + 4)))
                }
                None => Ok(None),
            };
        }
        let after = &rest[1..];
        let Some(address) = self.address(after)? else {
            return Ok(None);
        };
        if !after[address..].starts_with('>') {
            return Ok(None);
        }
        let url = &after[..address];
        Ok(Some((
            link(Attr::empty(), Inlines::str(url), url),
            address + 2,
        )))
    }

    fn reference(&mut self, identifier: &str, label: Option<&str>) -> Result<Inlines, Failure> {
        let label = match label {
            Some(label) => Some(self.nested(label)?.0),
            None if self.session.naming => return Ok(Inlines::default()),
            None => None,
        };
        Ok(Inlines::one(self.session.reference(identifier, label)))
    }

    fn index_term(&mut self, rest: &str, attributes: &Attributes) -> Result<Match, Failure> {
        let found = self.find_index_term(rest, attributes)?;
        Ok(match found {
            Some((_, length)) if self.session.naming => Some((Inlines::default(), length)),
            found => found,
        })
    }

    fn find_index_term(&mut self, rest: &str, attributes: &Attributes) -> Result<Match, Failure> {
        if let Some(content) = rest.strip_prefix("(((") {
            self.session.charge(content.len().min(4096))?;
            if let Some(end) = content
                .find(')')
                .filter(|end| *end > 0 && content[*end..].starts_with(")))"))
            {
                return Ok(Some((
                    index_entry(&content[..end], attributes, Inlines::default()),
                    end + 6,
                )));
            }
        }
        let Some(content) = rest.strip_prefix("((") else {
            return Ok(None);
        };
        let Some(end) = content.find(['(', ')']).filter(|end| *end > 0) else {
            return Ok(None);
        };
        if !content[end..].starts_with("))") {
            return Ok(None);
        }
        let term = &content[..end];
        let mut attr = attributes.to_attr();
        attr.classes.push("index".to_owned());
        attr.key_values.push(("term".to_owned(), term.to_owned()));
        Ok(Some((
            Inlines::one(Inline::Span(attr, text(term).0)),
            end + 4,
        )))
    }

    fn attribute_reference(&mut self, rest: &str) -> Result<Match, Failure> {
        let name = rest[1..]
            .split(['}', '{', '\n', ' '])
            .next()
            .unwrap_or_default();
        let length = name.len() + 2;
        if !rest[length - 1..].starts_with('}') {
            self.session.charge(length)?;
            return Ok(None);
        }
        let Some(counter) = name.strip_prefix("counter:") else {
            let content = match self.session.attribute(name)? {
                Some(value) => text(&value),
                None if self.session.naming => Inlines::default(),
                None if is_attribute_name(name) => Inlines::str(&rest[..length]),
                None => return Ok(None),
            };
            return Ok(Some((content, length)));
        };
        let (counter, seed) = match counter.split_once(':') {
            Some((counter, seed)) => (counter, Some(seed)),
            None => (counter, None),
        };
        if self.session.naming {
            return Ok(Some((Inlines::default(), length)));
        }
        let attr = Attr {
            classes: vec!["counter".to_owned()],
            key_values: vec![("name".to_owned(), counter.to_owned())],
            ..Attr::empty()
        };
        Ok(counter_request(counter, seed).map(|request| {
            let count = Inline::Span(attr, vec![Inline::Str(request)]);
            (Inlines::one(count), length)
        }))
    }

    /// The length of a web address. One without a label after it does not
    /// include closing punctuation.
    fn address(&mut self, source: &str) -> Result<Option<usize>, Failure> {
        const PUNCTUATION: [char; 7] = ['.', ',', ';', ':', '!', '?', ')'];
        let Some(scheme) = LINK_SCHEMES
            .iter()
            .find(|scheme| source.starts_with(**scheme))
        else {
            return Ok(None);
        };
        let end = source
            .find(|ch: char| ch.is_whitespace() || matches!(ch, '[' | '>'))
            .unwrap_or(source.len());
        self.session.charge(end)?;
        let mut address = &source[..end];
        if !source[end..].starts_with('[') {
            let stop = address
                .match_indices(PUNCTUATION)
                .find(|(index, _)| {
                    let after = source[index + 1..].chars().next();
                    after.is_none_or(|after| after.is_whitespace() || PUNCTUATION.contains(&after))
                })
                .map(|(index, _)| index)
                .filter(|index| *index >= scheme.len());
            address = &address[..stop.unwrap_or(end)];
        }
        Ok((address.len() > scheme.len()).then_some(address.len()))
    }

    fn named_macro(&mut self, rest: &str) -> Result<Match, Failure> {
        if let Some(length) = self.address(rest)? {
            let url = &rest[..length];
            let after = &rest[length..];
            if !url.starts_with("mailto:") || !after.starts_with('[') {
                if let Some((label, attributes, used)) = link_label(after) {
                    let label = if label.is_empty() {
                        Inlines::str(url)
                    } else {
                        self.nested(&label)?
                    };
                    return Ok(Some((
                        link(attributes.to_attr(), label, url),
                        length + used,
                    )));
                }
                return Ok(Some((link(Attr::empty(), Inlines::str(url), url), length)));
            }
        }
        let Some(name_length) = rest
            .bytes()
            .take(LONGEST_MACRO_NAME + 1)
            .position(|byte| byte == b':')
        else {
            return Ok(None);
        };
        let name = &rest[..name_length];
        if !matches!(
            name,
            "link"
                | "mailto"
                | "xref"
                | "image"
                | "icon"
                | "kbd"
                | "btn"
                | "menu"
                | "stem"
                | "latexmath"
                | "asciimath"
                | "footnote"
                | "footnoteref"
                | "pass"
                | "anchor"
                | "indexterm"
                | "indexterm2"
        ) {
            return Ok(None);
        }
        let Some(after) = rest[name_length..].strip_prefix(':') else {
            return Ok(None);
        };
        self.session
            .charge(after.find([' ', '\n']).unwrap_or(after.len()))?;
        let Some((target, target_length)) = macro_target(after) else {
            return Ok(None);
        };
        let body = &after[target_length..];
        let head = name_length + 1 + target_length;
        let found = match name {
            "xref" | "footnote" | "stem" | "latexmath" | "asciimath" | "indexterm"
            | "indexterm2" => {
                let line = body.find('\n').map_or(body, |end| &body[..end]);
                self.session.charge(line.len())?;
                let Some((content, used)) = bracketed(line) else {
                    return Ok(None);
                };
                let inlines = match name {
                    "xref" => self.reference(&target, (!content.is_empty()).then_some(&content))?,
                    "footnote" => self.footnote(&target, &content)?,
                    "indexterm" | "indexterm2" if self.session.naming => Inlines::default(),
                    "indexterm" => {
                        index_entry(&content, &Attributes::default(), Inlines::default())
                    }
                    "indexterm2" => index_entry(&content, &Attributes::default(), text(&content)),
                    _ => Inlines::one(Inline::Math(MathType::InlineMath, content)),
                };
                (inlines, used)
            }
            _ => {
                let Some((attributes, used)) = attribute_list(body) else {
                    self.session.charge(body.len().min(4096))?;
                    return Ok(None);
                };
                self.session.charge(used)?;
                let Some(inlines) = self.macro_with_attributes(name, &target, &attributes)? else {
                    return Ok(None);
                };
                (inlines, used)
            }
        };
        Ok(Some((found.0, head + found.1)))
    }

    fn macro_with_attributes(
        &mut self,
        name: &str,
        target: &str,
        attributes: &Attributes,
    ) -> Result<Option<Inlines>, Failure> {
        let first = attributes.style();
        if self.session.naming && matches!(name, "image" | "icon" | "kbd" | "btn" | "menu" | "pass")
        {
            return Ok(Some(Inlines::default()));
        }
        Ok(Some(match name {
            "link" | "mailto" => {
                let label = if first.is_empty() {
                    Inlines::str(target)
                } else {
                    self.nested(first)?
                };
                link(attributes.to_attr(), label, target)
            }
            "image" => Inlines::one(self.session.image(target, attributes, attributes.to_attr())),
            "icon" if self.session.attribute("icons")?.as_deref() == Some("font") => {
                let mut attr = attributes.to_attr();
                attr.classes
                    .extend(["fa".to_owned(), format!("fa-{target}")]);
                Inlines::one(Inline::Span(attr, Vec::new()))
            }
            "icon" => {
                let mut attr = attributes.to_attr();
                attr.classes.push("icon".to_owned());
                let directory = self.session.attribute("iconsdir")?;
                let directory = directory.as_deref().unwrap_or("./images/icons");
                let kind = self.session.attribute("icontype")?;
                let kind = kind.as_deref().unwrap_or("png");
                Inlines::one(Inline::Image(
                    attr,
                    Vec::new(),
                    Target {
                        url: format!("{directory}/{target}.{kind}"),
                        title: String::new(),
                    },
                ))
            }
            "kbd" => {
                let mut attr = attributes.to_attr();
                attr.classes.push("kbd".to_owned());
                let mut keys = Inlines::default();
                for (index, key) in first.split('+').enumerate() {
                    if index > 0 {
                        keys.append(Inlines::str("+"));
                    }
                    keys.append(control(attr.clone(), Inlines::str(key.trim())));
                }
                keys
            }
            "btn" => {
                let mut attr = attributes.to_attr();
                attr.classes.push("button".to_owned());
                control(attr, Inlines::str(format!("[{}]", first.trim())))
            }
            "menu" => {
                let mut attr = attributes.to_attr();
                attr.classes.push("menu".to_owned());
                let mut path = target.to_owned();
                for entry in first
                    .split('>')
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty())
                {
                    path.push_str("\u{a0}\u{203a}\u{a0}");
                    path.push_str(entry);
                }
                control(attr, text(&path))
            }
            "footnoteref" => {
                if first.is_empty() {
                    return Ok(None);
                }
                let note = self.footnote(first, attributes.positional(1))?;
                wrapped(note, attributes)
            }
            "pass" => {
                let raw = self.session.raw_inlines(first)?;
                if raw.is_empty() {
                    return Ok(Some(raw));
                }
                wrapped(raw, attributes)
            }
            _ => self.anchor(target, "")?,
        }))
    }

    fn footnote(&mut self, name: &str, content: &str) -> Result<Inlines, Failure> {
        let content = self.nested(content)?.0;
        let note = self.session.footnote(name, vec![Block::Para(content)])?;
        Ok(Inlines::one(Inline::Note(note)))
    }
}

fn is_attribute_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
}

fn control(attr: Attr, label: Inlines) -> Inlines {
    Inlines::one(Inline::Span(attr, vec![Inline::Strong(label.0)]))
}

fn index_entry(terms: &str, attributes: &Attributes, label: Inlines) -> Inlines {
    let mut attr = attributes.to_attr();
    attr.classes.push("index".to_owned());
    let terms: Vec<&str> = terms.split(',').map(str::trim).collect();
    attr.key_values.push(("term".to_owned(), terms.join(",")));
    Inlines::one(Inline::Span(attr, label.0))
}

fn link(attr: Attr, label: Inlines, url: &str) -> Inlines {
    Inlines::one(Inline::Link(
        attr,
        label.0,
        Target {
            url: url.to_owned(),
            title: String::new(),
        },
    ))
}

fn wrapped(inlines: Inlines, attributes: &Attributes) -> Inlines {
    if attributes.has_formatting() {
        Inlines::one(Inline::Span(attributes.to_wrapper(), inlines.0))
    } else {
        inlines
    }
}

/// Every word of monospaced text is code of its own; other markup stays and
/// has its own words set as code.
fn monospace(inlines: Vec<Inline>, attributes: &Attributes) -> Inlines {
    let mut output = Inlines::default();
    for inline in inlines {
        output.append(match inline {
            Inline::Str(word) => Inlines::one(Inline::Code(attributes.to_attr(), word)),
            inline => wrapped(Inlines(code_words(vec![inline])), attributes),
        });
    }
    output
}

pub(super) fn code_words(mut inlines: Vec<Inline>) -> Vec<Inline> {
    walk_inlines(&mut inlines, &mut |inline| match inline {
        Inline::Str(word) => *inline = Inline::Code(Attr::empty(), std::mem::take(word)),
        Inline::Link(_, _, target) if target.title == UNLABELED => {
            target.title = UNLABELED_CODE.to_owned();
        }
        _ => {}
    });
    inlines
}

/// Text between single or double marks. Double marks work anywhere; single
/// ones only around whole words. A backslash keeps a mark in the text.
fn enclosed(source: &str, mark: char, constrained: bool) -> Option<(Cow<'_, str>, usize)> {
    let double: String = [mark, mark].iter().collect();
    if let Some(content) = source.strip_prefix(&double)
        && let Some(end) = unescaped(content, mark)
            .find(|end| content[*end..].starts_with(&double))
            .filter(|end| *end > 0)
    {
        return Some((without_escapes(&content[..end], mark), end + 4));
    }
    let content = source.strip_prefix(mark).filter(|_| constrained)?;
    if content.starts_with(char::is_whitespace) {
        return None;
    }
    let end = unescaped(content, mark).next().filter(|end| *end > 0)?;
    let closes = content[end + 1..]
        .chars()
        .next()
        .is_none_or(|after| after.is_whitespace() || after == '+' || is_punctuation(after));
    closes.then(|| (without_escapes(&content[..end], mark), end + 2))
}

/// Where `mark` stands without a backslash before it.
fn unescaped(content: &str, mark: char) -> impl Iterator<Item = usize> + '_ {
    let mut escaped = false;
    content.char_indices().filter_map(move |(index, ch)| {
        let found = ch == mark && !escaped;
        escaped = ch == '\\';
        found.then_some(index)
    })
}

fn without_escapes(content: &str, mark: char) -> Cow<'_, str> {
    if content.contains('\\') {
        content
            .replace(&format!("\\{mark}"), &mark.to_string())
            .into()
    } else {
        content.into()
    }
}

/// Superscripts and subscripts hold no white space.
fn raised(source: &str, mark: char) -> Option<(&str, usize)> {
    let content = source.strip_prefix(mark)?;
    let end = content.find(|ch: char| ch == mark || ch.is_whitespace())?;
    (end > 0 && content[end..].starts_with(mark)).then_some((&content[..end], end + 2))
}

/// The target of a macro, up to its opening bracket. `++text++` and
/// `pass:[text]` hide characters the target could not hold otherwise.
pub(super) fn macro_target(source: &str) -> Option<(String, usize)> {
    let mut target = String::new();
    let mut rest = source;
    loop {
        let first = rest.chars().next()?;
        if first == '[' {
            return Some((target, source.len() - rest.len()));
        }
        if first.is_whitespace() {
            return None;
        }
        if let Some(raw) = rest.strip_prefix("++") {
            let (raw, after) = raw.split_once("++")?;
            target.push_str(raw);
            rest = after;
        } else if first == '+' {
            return None;
        } else if let Some(raw) = rest.strip_prefix("pass:[") {
            let (raw, after) = raw.split_once(']')?;
            target.push_str(raw);
            rest = after;
        } else {
            target.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
}

/// Bracketed text with balanced brackets; `\]` stands for a bracket.
fn bracketed(source: &str) -> Option<(String, usize)> {
    let mut content = String::new();
    let mut depth = 0_usize;
    let mut chars = source.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '\\' if chars.peek().is_some_and(|(_, next)| *next == ']') => {
                chars.next();
                content.push(']');
            }
            '[' => {
                if depth > 0 {
                    content.push('[');
                }
                depth += 1;
            }
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some((content, index + 1));
                }
                content.push(']');
            }
            _ if depth == 0 => return None,
            _ => content.push(ch),
        }
    }
    None
}

fn is_email_name(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '.' | '_' | '+' | '-')
}

fn email_length(source: &str) -> Option<usize> {
    let at = source.find(|ch| !is_email_name(ch))?;
    let domain = source[at..].strip_prefix('@')?;
    let host = domain.find(|ch: char| !ch.is_alphanumeric())?;
    let top = domain[host..].strip_prefix('.').filter(|_| host > 0)?;
    let end = top
        .find(|ch: char| !ch.is_alphanumeric())
        .unwrap_or(top.len());
    let length = top[..end].chars().count();
    ((2..=5).contains(&length) && top[..end].chars().all(char::is_alphabetic))
        .then_some(at + host + end + 2)
}

/// The Latin-1 character names, in code point order from U+00A0.
const LATIN1_NAMES: &[&str] = &[
    "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf",
    "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro",
    "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12", "frac34", "iquest",
    "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave", "Eacute",
    "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve", "Oacute",
    "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute",
    "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil",
    "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde",
    "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash", "ugrave", "uacute", "ucirc",
    "uuml", "yacute", "thorn", "yuml",
];

/// Named references beyond Latin-1 are left alone.
fn character_reference(source: &str) -> Option<(char, usize)> {
    let content = source.strip_prefix('&')?;
    let end = content
        .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '#'))
        .filter(|end| content[*end..].starts_with(';'))?;
    let name = &content[..end];
    let character = match name {
        "amp" | "AMP" => '&',
        "lt" | "LT" => '<',
        "gt" | "GT" => '>',
        "quot" | "QUOT" => '"',
        "COPY" => '\u{a9}',
        "REG" => '\u{ae}',
        _ => match name.strip_prefix('#') {
            Some(number) => char::from_u32(match number.strip_prefix(['x', 'X']) {
                Some(digits) => u32::from_str_radix(digits, 16).ok()?,
                None => number.parse().ok()?,
            })?,
            None => {
                let index = LATIN1_NAMES.iter().position(|known| *known == name)?;
                char::from_u32(0xa0 + u32::try_from(index).ok()?)?
            }
        },
    };
    Some((character, end + 2))
}
