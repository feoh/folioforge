//! Org objects: markup, links, notes, entities and citations.

use super::Extensions;
use crate::layout::blocks::stringify;
use crate::rst::is_uri;
use folio_core::model::{Attr, Block, Inline, MathType, QuoteType, Target};
use std::collections::HashMap;

/// Markup nested deeper than this is read as text.
const MAX_DEPTH: usize = 48;

pub(super) struct Notes<'a> {
    pub(super) definitions: &'a HashMap<String, Vec<Block>>,
}

pub(super) fn parse(source: &str, extensions: Extensions, notes: &Notes<'_>) -> Vec<Inline> {
    let chars: Vec<char> = source.chars().collect();
    let mut parser = Parser {
        chars: &chars,
        at: 0,
        extensions,
        notes,
        depth: 0,
        out: Vec::new(),
        in_link: false,
    };
    parser.run();
    parser.out
}

struct Parser<'a> {
    chars: &'a [char],
    at: usize,
    extensions: Extensions,
    notes: &'a Notes<'a>,
    depth: usize,
    out: Vec<Inline>,
    in_link: bool,
}

fn attr(classes: &[&str]) -> Attr {
    Attr {
        classes: classes.iter().map(|class| (*class).to_owned()).collect(),
        ..Attr::empty()
    }
}

/// White space that separates words; Unicode spaces are ordinary text.
fn is_space(ch: char) -> bool {
    ch.is_ascii_whitespace()
}

fn is_blank(ch: Option<char>) -> bool {
    ch.is_none_or(is_space)
}

impl Parser<'_> {
    fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.at + offset).copied()
    }
    fn before(&self) -> Option<char> {
        self.at.checked_sub(1).map(|index| self.chars[index])
    }
    fn starts(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(offset, ch)| self.peek(offset) == Some(ch))
    }
    fn find(&self, from: usize, text: &str) -> Option<usize> {
        let pattern: Vec<char> = text.chars().collect();
        self.chars[from.min(self.chars.len())..]
            .windows(pattern.len())
            .position(|window| window == pattern)
            .map(|offset| from + offset)
    }
    fn slice(&self, from: usize, to: usize) -> String {
        self.chars[from..to].iter().collect()
    }
    fn text(&mut self, text: &str) {
        match self.out.last_mut() {
            Some(Inline::Str(last)) => last.push_str(text),
            _ => self.out.push(Inline::Str(text.to_owned())),
        }
    }
    fn nested(&self, from: usize, to: usize, in_link: bool) -> Vec<Inline> {
        let mut parser = Parser {
            chars: &self.chars[from..to],
            at: 0,
            extensions: self.extensions,
            notes: self.notes,
            depth: self.depth + 1,
            out: Vec::new(),
            in_link: self.in_link || in_link,
        };
        parser.run();
        parser.out
    }

    fn run(&mut self) {
        while let Some(ch) = self.peek(0) {
            if is_space(ch) {
                self.space();
            } else if self.depth >= MAX_DEPTH || !self.object(ch) {
                self.symbol(ch);
            }
        }
        while matches!(self.out.last(), Some(Inline::Space | Inline::SoftBreak)) {
            self.out.pop();
        }
    }

    fn space(&mut self) {
        let start = self.at;
        while self.peek(0).is_some_and(is_space) {
            self.at += 1;
        }
        let line = self.chars[start..self.at].contains(&'\n');
        if !self.out.is_empty() && self.out.last() != Some(&Inline::LineBreak) {
            self.out.push(if line {
                Inline::SoftBreak
            } else {
                Inline::Space
            });
        }
    }

    fn symbol(&mut self, ch: char) {
        if self.extensions.special_strings() {
            for (source, special) in [("...", "…"), ("---", "—"), ("--", "–")] {
                if self.starts(source) {
                    self.at += source.len();
                    return self.text(special);
                }
            }
        }
        self.at += 1;
        if ch == '\'' && self.extensions.smart_quotes() {
            return self.text("’");
        }
        self.text(ch.encode_utf8(&mut [0; 4]));
    }

    fn object(&mut self, ch: char) -> bool {
        match ch {
            '*' | '/' | '_' | '+' | '=' | '~' if self.extensions.emphasis && self.markup(ch) => {
                true
            }
            '_' | '^' => self.script(ch),
            '[' => self.note() || self.citation() || self.link(),
            '<' => self.target() || self.angle_link(),
            '\\' => self.command(),
            '$' => self.dollar_math(),
            '@' if self.starts("@@") => self.export_snippet(),
            '"' | '\'' if self.extensions.smart_quotes() => self.quotation(ch),
            's' if self.starts("src_") => self.source(),
            _ if ch.is_alphabetic() && !self.before().is_some_and(char::is_alphanumeric) => {
                self.bare_citation() || self.plain_link()
            }
            _ => false,
        }
    }

    /// The end of text enclosed in `mark`, which may span two lines.
    fn markup_end(&self, mark: char) -> Option<usize> {
        let opens =
            is_blank(self.before()) || self.before().is_some_and(|ch| "-('\"{*/_+".contains(ch));
        if !opens || is_blank(self.peek(1)) {
            return None;
        }
        let mut lines = 0;
        for index in self.at + 1..self.chars.len() {
            let ch = self.chars[index];
            if ch == '\n' {
                lines += 1;
                if lines > 1 {
                    return None;
                }
            }
            let next = self.chars.get(index + 1).copied();
            // The same mark opening again leaves this one unmatched.
            if ch == mark
                && !matches!(mark, '=' | '~')
                && index > self.at + 1
                && self.chars[index - 1].is_whitespace()
                && !is_blank(next)
            {
                return None;
            }
            let closes = ch == mark
                && index > self.at + 1
                && !self.chars[index - 1].is_whitespace()
                && (is_blank(next) || next.is_some_and(|ch| "-.,:!?;'\")}[*/_+=~\\".contains(ch)));
            if closes && next != Some(mark) {
                return Some(index);
            }
        }
        None
    }

    fn markup(&mut self, mark: char) -> bool {
        let Some(end) = self.markup_end(mark) else {
            return false;
        };
        let start = self.at + 1;
        let inline = if matches!(mark, '=' | '~') {
            let code = self.slice(start, end).replace('\n', " ");
            let classes: &[&str] = if mark == '=' { &["verbatim"] } else { &[] };
            Inline::Code(attr(classes), code)
        } else {
            let inner = self.nested(start, end, false);
            match mark {
                '*' => Inline::Strong(inner),
                '/' => Inline::Emph(inner),
                '_' => Inline::Underline(inner),
                _ => Inline::Strikeout(inner),
            }
        };
        self.out.push(inline);
        self.at = end + 1;
        true
    }

    fn script(&mut self, mark: char) -> bool {
        if !self.extensions.scripts || !matches!(self.out.last(), Some(Inline::Str(_))) {
            return false;
        }
        let start = self.at + 1;
        let (inner, end) = if self.peek(1) == Some('{') {
            let mut level = 0;
            let close = self.chars[start..].iter().position(|ch| {
                match ch {
                    '{' => level += 1,
                    '}' => level -= 1,
                    _ => {}
                }
                level == 0
            });
            let Some(close) = close else { return false };
            (
                self.nested(start + 1, start + close, false),
                start + close + 1,
            )
        } else if self.extensions.braced_scripts_only {
            return false;
        } else if self.peek(1) == Some('*') {
            (vec![Inline::Str("*".into())], start + 1)
        } else {
            let sign = usize::from(matches!(self.peek(1), Some('+' | '-')));
            let length = self.chars[start + sign..]
                .iter()
                .take_while(|ch| ch.is_alphanumeric())
                .count();
            if length == 0 {
                return false;
            }
            let end = start + sign + length;
            (vec![Inline::Str(self.slice(start, end))], end)
        };
        self.out.push(if mark == '_' {
            Inline::Subscript(inner)
        } else {
            Inline::Superscript(inner)
        });
        self.at = end;
        true
    }

    fn note(&mut self) -> bool {
        if !self.starts("[fn:") {
            return false;
        }
        let enabled = self.extensions.notes;
        let mut level = 0;
        let close = self.chars[self.at..].iter().position(|ch| {
            match ch {
                '[' => level += 1,
                ']' => level -= 1,
                _ => {}
            }
            level == 0
        });
        let Some(close) = close.map(|offset| self.at + offset) else {
            return false;
        };
        let start = self.at + 4;
        let colon = self.chars[start..close].iter().position(|ch| *ch == ':');
        let contents = match colon {
            Some(colon) => {
                let inner = self.nested(start + colon + 1, close, false);
                let blank = inner
                    .iter()
                    .take_while(|inline| **inline == Inline::Space)
                    .count();
                vec![Block::Para(inner[blank..].to_vec())]
            }
            None => match self.notes.definitions.get(&self.slice(start, close)) {
                Some(blocks) => blocks.clone(),
                None => return false,
            },
        };
        if enabled {
            self.out.push(Inline::Note(contents));
        }
        self.at = close + 1;
        true
    }

    /// Citations keep their source text until a citation processor runs.
    fn citation(&mut self) -> bool {
        if !self.extensions.citations {
            return false;
        }
        if !self.starts("[cite:") && !self.starts("[cite/") {
            return false;
        }
        let Some(close) = self.find(self.at, "]") else {
            return false;
        };
        let source = self.slice(self.at, close + 1);
        let Some(citations) = citations(&source, self.extensions, self.notes) else {
            return false;
        };
        self.out.push(Inline::Cite(citations, words(&source)));
        self.at = close + 1;
        true
    }

    fn bare_citation(&mut self) -> bool {
        let end = self.chars[self.at..]
            .iter()
            .position(|ch| is_space(*ch) || "[]()".contains(*ch))
            .map_or(self.chars.len(), |offset| self.at + offset);
        let source = self.slice(self.at, end);
        let Some((command, keys)) = source.split_once(':') else {
            return false;
        };
        let mode = match command {
            "cite" | "citep" => folio_core::model::CitationMode::NormalCitation,
            "citet" => folio_core::model::CitationMode::AuthorInText,
            _ => return false,
        };
        let keys = keys.trim_end_matches(['.', ',', ';', ':']);
        if keys.is_empty() {
            return false;
        }
        let citations = keys.split(',').map(|key| citation_for(key, mode)).collect();
        let source = format!("{command}:{keys}");
        self.at += source.chars().count();
        self.out.push(Inline::Cite(citations, words(&source)));
        true
    }

    fn link(&mut self) -> bool {
        if !self.starts("[[") || self.in_link {
            return false;
        }
        let start = self.at + 2;
        let mut close = start;
        while let Some(&ch) = self.chars.get(close) {
            match ch {
                '\\' => close += 2,
                ']' => break,
                _ => close += 1,
            }
        }
        if close >= self.chars.len() || close == start {
            return false;
        }
        let target = self
            .slice(start, close)
            .replace("\\[", "[")
            .replace("\\]", "]")
            .replace('\n', " ");
        let (label, end) = if self.chars.get(close + 1) == Some(&'[') {
            let Some(end) = self.find(close + 2, "]]") else {
                return false;
            };
            let mut end = end;
            while self.chars.get(end + 2) == Some(&']') {
                end += 1;
            }
            (Some((close + 2, end)), end + 2)
        } else if self.chars.get(close + 1) == Some(&']') {
            (None, close + 2)
        } else {
            return false;
        };
        let inline = match label {
            None => plain_target(&target),
            Some((from, to)) => {
                let source = self.slice(from, to);
                let image = link_path(&source).filter(|path| is_image(path));
                let label = match image {
                    Some(path) if !source.contains(is_space) => vec![image_of(path)],
                    _ => self.nested(from, to, true),
                };
                link_to(&target, label)
            }
        };
        self.out.push(inline);
        self.at = end;
        true
    }

    fn target(&mut self) -> bool {
        if !self.starts("<<") || self.peek(2) == Some('<') {
            return false;
        }
        let Some(close) = self.find(self.at, ">>") else {
            return false;
        };
        let name = self.slice(self.at + 2, close);
        if name.is_empty() || name.contains(['<', '>', '\n']) {
            return false;
        }
        self.out.push(Inline::Span(
            Attr {
                identifier: name,
                ..Attr::empty()
            },
            Vec::new(),
        ));
        self.at = close + 2;
        while self.peek(0) == Some(' ') {
            self.at += 1;
        }
        true
    }

    fn angle_link(&mut self) -> bool {
        let Some(close) = self.find(self.at, ">") else {
            return false;
        };
        let source = self.slice(self.at + 1, close);
        if source.contains(is_space) || !is_uri(&source) {
            return false;
        }
        self.out.push(address(&source));
        self.at = close + 1;
        true
    }

    fn plain_link(&mut self) -> bool {
        if self.in_link {
            return false;
        }
        let end = self.chars[self.at..]
            .iter()
            .position(|ch| is_space(*ch) || "<>[]()".contains(*ch))
            .map_or(self.chars.len(), |offset| self.at + offset);
        let source = self.slice(self.at, end);
        let source = source.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '"', '/']);
        let has_rest = source
            .split_once(':')
            .is_some_and(|(_, rest)| !rest.is_empty());
        if !has_rest || !is_uri(source) {
            return false;
        }
        self.at += source.chars().count();
        self.out.push(address(source));
        true
    }

    fn command(&mut self) -> bool {
        if self.starts("\\\\") && matches!(self.peek(2), Some('\n' | ' ')) {
            let line_end = self.chars[self.at + 2..]
                .iter()
                .take_while(|ch| **ch != '\n')
                .all(|ch| is_space(*ch))
                && self.chars[self.at..].contains(&'\n');
            if line_end {
                self.at += 2;
                while self.peek(0).is_some_and(is_space) {
                    self.at += 1;
                }
                self.out.push(Inline::LineBreak);
                return true;
            }
        }
        for (open, close, kind) in [
            ("\\(", "\\)", MathType::InlineMath),
            ("\\[", "\\]", MathType::DisplayMath),
        ] {
            if self.starts(open)
                && let Some(end) = self.find(self.at + 2, close)
            {
                self.out
                    .push(Inline::Math(kind, self.slice(self.at + 2, end)));
                self.at = end + 2;
                return true;
            }
        }
        if self.starts("\\-") && self.extensions.special_strings() {
            self.at += 2;
            self.text("\u{ad}");
            return true;
        }
        if self.starts("\\begin{")
            && let Some(name_end) = self.find(self.at, "}")
        {
            let name = self.slice(self.at + 7, name_end);
            let closing = format!("\\end{{{name}}}");
            if let Some(end) = self.find(name_end, &closing) {
                let end = end + closing.chars().count();
                self.out
                    .push(Inline::RawInline("latex".into(), self.slice(self.at, end)));
                self.at = end;
                return true;
            }
        }
        if !self.extensions.entities {
            return false;
        }
        let letters = self.chars[self.at + 1..]
            .iter()
            .take_while(|ch| ch.is_ascii_alphabetic())
            .count();
        if letters == 0 {
            return false;
        }
        let mut end = self.at + 1 + letters;
        let name = self.slice(self.at + 1, end);
        if let Some(text) = entity(&name) {
            if self.chars[end..].starts_with(&['{', '}']) {
                end += 2;
            }
            self.at = end;
            self.text(&text);
            return true;
        }
        while let Some(open @ ('[' | '{')) = self.chars.get(end).copied() {
            let close = if open == '[' { "]" } else { "}" };
            let Some(argument) = self.find(end, close) else {
                break;
            };
            end = argument + 1;
        }
        self.out
            .push(Inline::RawInline("latex".into(), self.slice(self.at, end)));
        self.at = end;
        true
    }

    fn dollar_math(&mut self) -> bool {
        if self.starts("$$") {
            let Some(end) = self
                .find(self.at + 2, "$$")
                .filter(|end| *end > self.at + 2)
            else {
                return false;
            };
            self.out.push(Inline::Math(
                MathType::DisplayMath,
                self.slice(self.at + 2, end),
            ));
            self.at = end + 2;
            return true;
        }
        if is_blank(self.peek(1)) || self.peek(1).is_some_and(|ch| ".,;?".contains(ch)) {
            return false;
        }
        let Some(end) = self.find(self.at + 1, "$") else {
            return false;
        };
        let last = self.chars[end - 1];
        let after = self.chars.get(end + 1).copied();
        let source = self.slice(self.at + 1, end);
        if last.is_whitespace()
            || ".,".contains(last)
            || after.is_some_and(char::is_alphanumeric)
            || source.matches('\n').count() > 2
        {
            return false;
        }
        self.out.push(Inline::Math(MathType::InlineMath, source));
        self.at = end + 1;
        true
    }

    fn export_snippet(&mut self) -> bool {
        let Some(end) = self.find(self.at + 2, "@@") else {
            return false;
        };
        let source = self.slice(self.at + 2, end);
        let Some((format, contents)) = source.split_once(':') else {
            return false;
        };
        self.out
            .push(Inline::RawInline(format.to_owned(), contents.to_owned()));
        self.at = end + 2;
        true
    }

    fn quotation(&mut self, mark: char) -> bool {
        if !(is_blank(self.before()) || self.before().is_some_and(|ch| "([{\"'-".contains(ch)))
            || is_blank(self.peek(1))
        {
            return false;
        }
        let end = (self.at + 2..self.chars.len()).find(|&index| {
            self.chars[index] == mark
                && !self.chars[index - 1].is_whitespace()
                && !self
                    .chars
                    .get(index + 1)
                    .is_some_and(|ch| ch.is_alphanumeric())
        });
        let Some(end) = end else { return false };
        let kind = if mark == '"' {
            QuoteType::DoubleQuote
        } else {
            QuoteType::SingleQuote
        };
        self.out
            .push(Inline::Quoted(kind, self.nested(self.at + 1, end, false)));
        self.at = end + 1;
        true
    }

    fn source(&mut self) -> bool {
        if self.before().is_some_and(char::is_alphanumeric) {
            return false;
        }
        let start = self.at + 4;
        let length = self.chars[start..]
            .iter()
            .take_while(|ch| ch.is_alphanumeric() || **ch == '-')
            .count();
        let mut open = start + length;
        let mut exports = true;
        if self.chars.get(open) == Some(&'[') {
            let Some(close) = self.find(open, "]") else {
                return false;
            };
            exports = !self.slice(open, close).contains(":exports none");
            open = close + 1;
        }
        if length == 0 || self.chars.get(open) != Some(&'{') {
            return false;
        }
        let Some(close) = self.find(open, "}") else {
            return false;
        };
        if exports {
            let language = super::blocks::source_language(&self.slice(start, start + length));
            let code = self.slice(open + 1, close);
            self.out.push(Inline::Code(attr(&[&language]), code));
        }
        self.at = close + 1;
        true
    }
}

fn words(source: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    for word in source.split(is_space).filter(|word| !word.is_empty()) {
        if !out.is_empty() {
            out.push(Inline::Space);
        }
        out.push(Inline::Str(word.to_owned()));
    }
    out
}

fn citation_for(key: &str, mode: folio_core::model::CitationMode) -> folio_core::model::Citation {
    folio_core::model::Citation {
        id: key.trim().to_owned(),
        mode,
        prefix: Vec::new(),
        suffix: Vec::new(),
        note_number: 0,
        hash: 0,
    }
}

fn citations(
    source: &str,
    extensions: Extensions,
    notes: &Notes<'_>,
) -> Option<Vec<folio_core::model::Citation>> {
    use folio_core::model::CitationMode;
    let (style, rest) = source
        .strip_prefix("[cite")?
        .strip_suffix(']')?
        .split_once(':')?;
    let mode = match style {
        "/t" | "/text" => CitationMode::AuthorInText,
        "/na" | "/noauthor" => CitationMode::SuppressAuthor,
        _ => CitationMode::NormalCitation,
    };
    let mut result = Vec::new();
    for (index, part) in rest.split(';').enumerate() {
        let (prefix, key) = part.split_once('@')?;
        let end = key
            .find(|ch: char| is_space(ch) || ch == ',')
            .unwrap_or(key.len());
        let (key, suffix) = key.split_at(end);
        let mode = if index > 0 && mode == CitationMode::AuthorInText {
            CitationMode::NormalCitation
        } else {
            mode
        };
        let mut citation = citation_for(key, mode);
        citation.prefix = parse(prefix.trim(), extensions, notes);
        citation.suffix = parse(suffix, extensions, notes);
        if suffix.starts_with(is_space) {
            citation.suffix.insert(0, Inline::Space);
        }
        result.push(citation);
    }
    Some(result)
}

/// The Unicode text of an Org entity or a TeX symbol.
fn entity(name: &str) -> Option<String> {
    let special = match name {
        "nbsp" => "\u{a0}",
        "ndash" => "–",
        "mdash" => "—",
        "dots" | "hellip" => "…",
        "shy" => "\u{ad}",
        _ => "",
    };
    if !special.is_empty() {
        return Some(special.to_owned());
    }
    if let Some(text) = crate::common::decode_named_entity(name) {
        return Some(text);
    }
    let inlines = crate::texmath::tex_to_inlines(&format!("\\{name}")).ok()?;
    let text = stringify(&inlines);
    let trimmed = text.trim();
    (!trimmed.is_empty() && trimmed != name && !trimmed.contains('\\')).then(|| trimmed.to_owned())
}

fn is_image(path: &str) -> bool {
    let extension = path.rsplit_once('.').map(|(_, extension)| extension);
    extension.is_some_and(|extension| {
        matches!(
            extension.to_ascii_lowercase().as_str(),
            "jpeg" | "jpg" | "png" | "gif" | "svg" | "webp"
        )
    })
}

/// The address a link target stands for, unless it names something inside
/// the document.
fn link_path(target: &str) -> Option<String> {
    if let Some(path) = target.strip_prefix("file:") {
        return Some(if path.starts_with('/') && !path.starts_with("//") {
            format!("file://{path}")
        } else {
            path.to_owned()
        });
    }
    if target.starts_with('/') {
        return Some(format!("file://{target}"));
    }
    let relative = target.starts_with("./") || target.starts_with("../");
    let has_scheme = target.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "+-.".contains(ch))
    });
    (relative || has_scheme || target.starts_with('#')).then(|| target.to_owned())
}

fn image_of(path: String) -> Inline {
    Inline::Image(
        Attr::empty(),
        Vec::new(),
        Target {
            url: path,
            title: String::new(),
        },
    )
}

fn address(source: &str) -> Inline {
    Inline::Link(
        Attr::empty(),
        vec![Inline::Str(source.to_owned())],
        Target {
            url: source.to_owned(),
            title: String::new(),
        },
    )
}

fn plain_target(target: &str) -> Inline {
    match link_path(target) {
        Some(path) if is_image(&path) => image_of(path),
        _ => link_to(target, words(target)),
    }
}

/// Links to names are resolved once every anchor of the document is known.
fn link_to(target: &str, label: Vec<Inline>) -> Inline {
    let (attr, url) = match link_path(target) {
        Some(url) => (Attr::empty(), url),
        None => (attr(&[super::blocks::NAMED_LINK]), target.to_owned()),
    };
    Inline::Link(
        attr,
        label,
        Target {
            url,
            title: String::new(),
        },
    )
}
