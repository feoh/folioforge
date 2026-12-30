//! Text-level elements.

use super::super::tags::{Open, Tag, render, render_separately};
use super::builder::Inlines;
use super::elements::{is_block_element, is_embedded_element};
use super::parser::{Parser, attributes, epub_type, matching_end, style_property};
use crate::texmath::MathmlNode;
use base64::Engine as _;
use folio_core::model::{Attr, Inline, MathType, QuoteType, Target};

/// The kind of math a script element holds, if its type says so.
pub(super) fn script_math(open: &Open) -> Option<MathType> {
    let kind = open.attribute("type")?.strip_prefix("math/tex")?;
    Some(if kind.contains("display") {
        MathType::DisplayMath
    } else {
        MathType::InlineMath
    })
}

impl<'a> Parser<'a> {
    /// Text up to the end of an element, or nothing when something that may
    /// not stand in text comes first.
    pub fn inlines_until_end_of(&mut self, element: &str) -> Option<Inlines> {
        let mut inlines = Inlines::default();
        while self.at_end_of(element).is_none() {
            if self.error.is_some() || !self.inline(&mut inlines) {
                return None;
            }
        }
        Some(inlines)
    }

    /// Read one piece of text. Returns whether there was one.
    pub fn inline(&mut self, out: &mut Inlines) -> bool {
        match self.peek() {
            None => false,
            Some(Tag::Text(text)) => {
                self.index += 1;
                self.text(text, out);
                true
            }
            Some(tag @ Tag::Comment(_)) => {
                self.raw_tag(tag, out);
                self.index += 1;
                true
            }
            Some(Tag::Declaration(_)) if self.position.loose => false,
            Some(Tag::Declaration(_)) => {
                self.index += 1;
                true
            }
            Some(tag @ Tag::Close(name)) => {
                if self.interrupts(name) {
                    return false;
                }
                self.raw_tag(tag, out);
                self.index += 1;
                true
            }
            Some(Tag::Open(open)) => match self.inline_element(open) {
                Some(inlines) => {
                    out.append(inlines);
                    true
                }
                None => self.unknown_element(open, out),
            },
        }
    }

    fn interrupts(&self, name: &str) -> bool {
        is_block_element(name)
            || (name == "svg" && self.has_extension("raw_html"))
            || (self.position.loose && is_embedded_element(name))
    }

    /// Pass over the tag of an element that has no meaning in text.
    fn unknown_element(&mut self, open: &'a Open, out: &mut Inlines) -> bool {
        let is_checkbox = open.name == "input" && open.attribute("type") == Some("checkbox");
        let is_known = is_text_element(&open.name)
            && (open.name != "span" || self.has_extension("native_spans"));
        if is_checkbox || self.interrupts(&open.name) || is_known {
            return false;
        }
        if let Some(tag) = self.peek() {
            self.raw_tag(tag, out);
        }
        self.index += 1;
        true
    }

    /// Keep the next tag as it is, or take note that it is passed over.
    fn raw_tag(&mut self, tag: &Tag, out: &mut Inlines) {
        if self.has_extension("raw_html") {
            for html in render_separately(tag) {
                out.push(Inline::RawInline("html".into(), html));
            }
        } else {
            self.skip_tag();
        }
    }

    pub fn text(&self, text: &str, out: &mut Inlines) {
        if self.position.in_code && self.position.preformatted {
            for (index, line) in text.split('\n').enumerate() {
                if index > 0 {
                    out.push(Inline::LineBreak);
                }
                if !line.is_empty() {
                    let line = line.replace(' ', "\u{a0}");
                    out.push(Inline::Code(self.code.clone(), line));
                }
            }
        } else if self.position.in_code {
            if !text.is_empty() {
                let text = if self.has_extension("smart") {
                    let content = super::smart::read(self, text).into_vec();
                    crate::xml_doc::text_of(&content)
                } else {
                    collapse_spaces(text)
                };
                out.push(Inline::Code(self.code.clone(), text));
            }
        } else if self.position.preformatted {
            for (index, line) in text.split('\n').enumerate() {
                if index > 0 {
                    out.push(Inline::LineBreak);
                }
                let line = line.replace(' ', "\u{a0}");
                if self.has_extension("smart") {
                    out.append(super::smart::read(self, &line).into_vec());
                } else if !line.is_empty() {
                    out.push(Inline::Str(line));
                }
            }
        } else if self.has_extension("smart") {
            out.append(super::smart::read(self, text).into_vec());
        } else {
            self.text_with_math(text, out);
        }
    }

    fn text_with_math(&self, text: &str, out: &mut Inlines) {
        let mut rest = text;
        'text: while !rest.is_empty() {
            for (index, _) in rest.match_indices(['$', '\\']) {
                let escaped = rest[..index].ends_with('\\') && !rest[index..].starts_with('$');
                if !escaped && let Some((math, length)) = self.math_at(&rest[index..]) {
                    out.push_text(&rest[..index]);
                    out.push(math);
                    rest = &rest[index + length..];
                    continue 'text;
                }
            }
            out.push_text(rest);
            return;
        }
    }

    /// A reference or a math environment, for the `raw_tex` extension.
    fn raw_tex_at(&self, source: &str) -> Option<(Inline, usize)> {
        if !source.starts_with('\\') || !self.has_extension("raw_tex") {
            return None;
        }
        let argument = |command: &str| {
            let rest = source.strip_prefix(command)?.trim_start_matches(' ');
            let (argument, after) = rest.strip_prefix('{')?.split_once('}')?;
            Some((argument, source.len() - after.len()))
        };
        let length = if let Some((_, length)) = argument("\\ref").or_else(|| argument("\\eqref")) {
            length
        } else {
            let (name, start) = argument("\\begin")?;
            let end = format!("\\end{{{name}}}");
            if !crate::texmath::is_math_environment(name) {
                return None;
            }
            start + source[start..].find(&end)? + end.len()
        };
        let raw = Inline::RawInline("tex".into(), source[..length].to_owned());
        Some((raw, length))
    }

    /// TeX between delimiters or in environments that an extension enables.
    pub fn math_at(&self, source: &str) -> Option<(Inline, usize)> {
        if let Some(raw) = self.raw_tex_at(source) {
            return Some(raw);
        }
        const DELIMITERS: [(&str, &str, &str, MathType); 6] = [
            ("tex_math_dollars", "$$", "$$", MathType::DisplayMath),
            ("tex_math_dollars", "$", "$", MathType::InlineMath),
            (
                "tex_math_double_backslash",
                "\\\\(",
                "\\\\)",
                MathType::InlineMath,
            ),
            (
                "tex_math_double_backslash",
                "\\\\[",
                "\\\\]",
                MathType::DisplayMath,
            ),
            (
                "tex_math_single_backslash",
                "\\(",
                "\\)",
                MathType::InlineMath,
            ),
            (
                "tex_math_single_backslash",
                "\\[",
                "\\]",
                MathType::DisplayMath,
            ),
        ];
        for (extension, open, close, kind) in DELIMITERS {
            let Some(body) = source.strip_prefix(open) else {
                continue;
            };
            if !self.has_extension(extension) {
                continue;
            }
            let Some((tex, after)) = split_at_delimiter(body, close) else {
                continue;
            };
            let is_money = open == "$"
                && (tex.starts_with(char::is_whitespace)
                    || tex.ends_with(char::is_whitespace)
                    || after.starts_with(|next: char| next.is_ascii_digit()));
            if tex.is_empty() || is_money {
                continue;
            }
            let length = open.len() + tex.len() + close.len();
            return Some((Inline::Math(kind, tex.trim().to_owned()), length));
        }
        None
    }

    fn inline_element(&mut self, open: &'a Open) -> Option<Vec<Inline>> {
        let name = open.name.as_str();
        match name {
            "br" => {
                self.index += 1;
                Some(vec![Inline::LineBreak])
            }
            "em" | "i" => self.formatted(Inline::Emph),
            "strong" | "b" => self.formatted(Inline::Strong),
            "s" | "strike" | "del" => self.formatted(Inline::Strikeout),
            "u" | "ins" => self.formatted(Inline::Underline),
            "sup" => self.formatted(Inline::Superscript),
            "sub" => self.formatted(Inline::Subscript),
            "small" => self.formatted(|children| {
                let mut attr = Attr::empty();
                attr.classes.push("small".into());
                Inline::Span(attr, children)
            }),
            "mark" | "kbd" | "dfn" | "abbr" => self.attempt(|parser, open| {
                let children = parser.inlines_until_end_of(&open.name)?;
                let mut attr = attributes(open, &[]);
                attr.classes.insert(0, open.name.clone());
                Some(vec![Inline::Span(attr, children.into_vec())])
            }),
            "span" => self.attempt(|parser, open| parser.span(open)),
            "bdo" => self.attempt(|parser, open| {
                let children = parser.inlines_until_end_of("bdo")?.into_vec();
                let Some(direction) = open.attribute("dir") else {
                    return Some(children);
                };
                let mut attr = Attr::empty();
                attr.key_values.push(("dir".into(), direction.to_owned()));
                Some(vec![Inline::Span(attr, children)])
            }),
            "q" => self.attempt(|parser, open| parser.quotation(open)),
            "code" | "tt" | "samp" | "var" => self.attempt(|parser, open| {
                let mut attr = attributes(open, &[]);
                match open.name.as_str() {
                    "samp" => attr.classes.insert(0, "sample".into()),
                    "var" => attr.classes.insert(0, "variable".into()),
                    _ => {}
                }
                parser.position.in_code = true;
                let outer = std::mem::replace(&mut parser.code, attr);
                let children = parser.inlines_until_end_of(&open.name);
                parser.code = outer;
                children.map(Inlines::into_vec)
            }),
            "a" => self.attempt(|parser, open| parser.anchor(open)),
            "img" => {
                let source = open.attribute("src")?;
                self.index += 1;
                let mut alt = Inlines::default();
                alt.push_text(open.attribute("alt").unwrap_or_default());
                Some(vec![Inline::Image(
                    attributes(open, &["src", "alt", "title"]),
                    alt.into_vec(),
                    Target {
                        url: self.resolve_url(source),
                        title: open.attribute("title").unwrap_or_default().to_owned(),
                    },
                )])
            }
            "input" if self.position.in_list && open.attribute("type") == Some("checkbox") => {
                self.index += 1;
                let state = if open.attribute("checked").is_some() {
                    "☒"
                } else {
                    "☐"
                };
                Some(vec![Inline::Str(state.into()), Inline::Space])
            }
            "script" => {
                let kind = script_math(open)?;
                let tex = self.element_text();
                Some(vec![Inline::Math(kind, tex)])
            }
            "style" => {
                let start = self.index;
                self.skip_element();
                self.skip_tags(start..self.index);
                Some(Vec::new())
            }
            "svg" if !self.has_extension("raw_html") => {
                let start = self.index;
                self.skip_element();
                let source = render(&self.tags[start..self.index]);
                let mut attr = attributes(open, &[]);
                attr.key_values.clear();
                Some(vec![Inline::Image(
                    attr,
                    Vec::new(),
                    Target {
                        url: format!(
                            "data:image/svg+xml;base64,{}",
                            base64::engine::general_purpose::STANDARD.encode(source)
                        ),
                        title: String::new(),
                    },
                )])
            }
            "math" => Some(self.math(open)),
            _ => None,
        }
    }

    /// An element whose surrounding spaces belong outside it.
    fn formatted(&mut self, wrap: impl FnOnce(Vec<Inline>) -> Inline) -> Option<Vec<Inline>> {
        self.attempt(|parser, open| {
            let children = parser.inlines_until_end_of(&open.name)?;
            Some(outside_spaces(children, wrap))
        })
    }

    fn span(&mut self, open: &Open) -> Option<Vec<Inline>> {
        if !self.has_extension("native_spans") {
            return None;
        }
        let children = self.inlines_until_end_of("span")?.into_vec();
        let attr = attributes(open, &[]);
        let small_caps = attr.classes.iter().any(|class| class == "smallcaps")
            || open
                .attribute("style")
                .and_then(|style| style_property(style, "font-variant"))
                == Some("small-caps");
        Some(if small_caps {
            vec![Inline::SmallCaps(children)]
        } else {
            vec![Inline::Span(attr, children)]
        })
    }

    fn quotation(&mut self, open: &Open) -> Option<Vec<Inline>> {
        let kind = if self.in_single_quote {
            QuoteType::SingleQuote
        } else {
            QuoteType::DoubleQuote
        };
        self.in_single_quote = !self.in_single_quote;
        let children = self.inlines_until_end_of("q");
        self.in_single_quote = !self.in_single_quote;
        let cite = open.attribute("cite").map(str::to_owned);
        Some(outside_spaces(children?, |children| {
            let children = match cite {
                Some(cite) => {
                    let mut attr = Attr::empty();
                    attr.key_values.push(("cite".into(), cite));
                    vec![Inline::Span(attr, children)]
                }
                None => children,
            };
            Inline::Quoted(kind, children)
        }))
    }

    fn anchor(&mut self, open: &Open) -> Option<Vec<Inline>> {
        let reference = self.index - 1;
        let Some(href) = open.attribute("href") else {
            let mut attr = attributes(open, &["name"]);
            if attr.identifier.is_empty() {
                attr.identifier = open.attribute("name").unwrap_or_default().to_owned();
            }
            let children = self.anchor_text()?;
            return Some(outside_spaces(children, |children| {
                Inline::Span(attr, children)
            }));
        };
        let children = self.anchor_text()?;
        if open.has_role("doc-backlink") && self.drops_backlinks {
            return Some(Vec::new());
        }
        let is_epub_noteref = self.has_extension("epub_html_exts") && epub_type(open) == "noteref";
        if (is_epub_noteref || open.has_role("doc-noteref"))
            && let Some(id) = href.strip_prefix('#')
        {
            if self.in_note {
                return Some(vec![Inline::RawInline("noteref".into(), id.to_owned())]);
            }
            return Some(vec![Inline::Note(self.note(id, reference))]);
        }
        let target = Target {
            url: self.resolve_url(href),
            title: open.attribute("title").unwrap_or_default().to_owned(),
        };
        let attr = attributes(open, &["href", "title"]);
        Some(outside_spaces(children, |children| {
            Inline::Link(attr, children, target)
        }))
    }

    /// Unlike other elements, an anchor does not end with the input.
    fn anchor_text(&mut self) -> Option<Inlines> {
        let children = self.inlines_until_end_of("a")?;
        let last = self
            .index
            .checked_sub(1)
            .and_then(|last| self.tags.get(last));
        let is_closed = matches!(last, Some(Tag::Close(name)) if name == "a");
        (is_closed || self.peek().is_some()).then_some(children)
    }

    fn math(&mut self, open: &Open) -> Vec<Inline> {
        let start = self.index;
        let kind = if open.attribute("display") == Some("block") {
            MathType::DisplayMath
        } else {
            MathType::InlineMath
        };
        self.skip_element();
        let tags = &self.tags[start..self.index];
        let node = mathml_tree(tags);
        if let Some(tex) = node.as_ref().and_then(tex_annotation) {
            return vec![Inline::Math(kind, tex)];
        }
        match node.map(|node| crate::texmath::mathml_to_tex(&node)) {
            Some(Ok(tex)) if tex.is_empty() => Vec::new(),
            Some(Ok(tex)) => vec![Inline::Math(kind, tex)],
            _ => {
                let mut attr = Attr::empty();
                attr.classes.push("math".into());
                let mut text = Inlines::default();
                for tag in tags {
                    if let Tag::Text(part) = tag {
                        text.push_text(part);
                    }
                }
                vec![Inline::Span(attr, text.into_vec())]
            }
        }
    }

    fn skip_element(&mut self) {
        self.index = (matching_end(self.tags_here(), self.index) + 1).min(self.end);
    }

    fn element_text(&mut self) -> String {
        let start = self.index;
        self.skip_element();
        self.tags[start..self.index]
            .iter()
            .filter_map(|tag| match tag {
                Tag::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn resolve_url(&self, url: &str) -> String {
        let escaped = escape_url(url);
        match &self.base {
            Some(base) => join_url(base, &escaped),
            None => escaped,
        }
    }
}

/// Elements with a meaning in text. One that has no end stops the text.
/// Split at a delimiter. A backslash keeps a dollar sign from being one, and
/// math does not go past a blank line.
fn split_at_delimiter<'s>(body: &'s str, close: &str) -> Option<(&'s str, &'s str)> {
    let mut start = 0;
    loop {
        let end = start + body[start..].find(close)?;
        let backslashes = body[..end].bytes().rev().take_while(|byte| *byte == b'\\');
        if close.starts_with('$') && backslashes.count() % 2 == 1 {
            start = end + 1;
            continue;
        }
        let is_split = close.starts_with('$') && body[..end].contains("\n\n");
        return (!is_split).then(|| (&body[..end], &body[end + close.len()..]));
    }
}

fn is_text_element(name: &str) -> bool {
    matches!(
        name,
        "a" | "abbr"
            | "b"
            | "bdo"
            | "code"
            | "del"
            | "dfn"
            | "em"
            | "i"
            | "img"
            | "ins"
            | "kbd"
            | "mark"
            | "q"
            | "s"
            | "samp"
            | "small"
            | "span"
            | "strike"
            | "strong"
            | "sub"
            | "sup"
            | "tt"
            | "u"
            | "var"
    )
}

fn outside_spaces(children: Inlines, wrap: impl FnOnce(Vec<Inline>) -> Inline) -> Vec<Inline> {
    let (before, children, after) = children.extract_spaces();
    before
        .into_iter()
        .chain([wrap(children)])
        .chain(after)
        .collect()
}

fn collapse_spaces(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut in_space = false;
    for character in text.chars() {
        let space = super::builder::is_space(character);
        if !space {
            output.push(character);
        } else if !in_space {
            output.push(' ');
        }
        in_space = space;
    }
    output
}

/// Percent-encode the characters that may not stand in an address.
fn escape_url(url: &str) -> String {
    let mut escaped = String::with_capacity(url.len());
    for character in url.chars() {
        if character.is_ascii()
            && (character.is_ascii_whitespace()
                || matches!(
                    character,
                    '<' | '>' | '|' | '"' | '{' | '}' | '[' | ']' | '^' | '`'
                ))
        {
            escaped.push_str(&format!("%{:02X}", character as u32));
        } else {
            escaped.push(character);
        }
    }
    escaped
}

/// Split an address after its scheme and authority.
fn url_root(url: &str) -> Option<usize> {
    let scheme = url.find(':').filter(|end| {
        url.starts_with(|first: char| first.is_ascii_alphabetic())
            && url[..*end]
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
    })?;
    let after = scheme + 1;
    let Some(authority) = url[after..].strip_prefix("//") else {
        return Some(after);
    };
    Some(
        authority
            .find(['/', '?', '#'])
            .map_or(url.len(), |end| after + 2 + end),
    )
}

/// Resolve a reference against a base address.
fn join_url(base: &str, reference: &str) -> String {
    if url_root(reference).is_some() {
        return reference.to_owned();
    }
    let root = url_root(base);
    if reference.starts_with("//") {
        let scheme = base.split_once("//").map_or("", |(scheme, _)| scheme);
        return format!("{scheme}{reference}");
    }
    let (origin, path) = base.split_at(root.unwrap_or(0));
    if reference.starts_with('/') {
        return format!("{origin}{reference}");
    }
    let path = path.split(['?', '#']).next().unwrap_or_default();
    if reference.is_empty() || reference.starts_with('#') {
        return format!("{origin}{path}{reference}");
    }
    let directory = path.rfind('/').map_or("", |end| &path[..=end]);
    let (relative, suffix) =
        reference.split_at(reference.find(['?', '#']).unwrap_or(reference.len()));
    let mut segments: Vec<&str> = Vec::new();
    let joined = format!("{directory}{relative}");
    for segment in joined.split('/') {
        match segment {
            "." => {}
            ".." if segments
                .last()
                .is_some_and(|last| !last.is_empty() && *last != "..") =>
            {
                segments.pop();
            }
            _ => segments.push(segment),
        }
    }
    let path = segments.join("/");
    let separator = if root.is_some() && !path.starts_with('/') {
        "/"
    } else {
        ""
    };
    format!("{origin}{separator}{path}{suffix}")
}

/// Element tree of a MathML fragment, which must be well formed.
fn mathml_tree(tags: &[Tag]) -> Option<MathmlNode> {
    const MAX_MATH_DEPTH: usize = 128;
    let mut open: Vec<MathmlNode> = vec![MathmlNode::default()];
    for tag in tags {
        match tag {
            Tag::Open(start) => {
                if open.len() > MAX_MATH_DEPTH || !is_mathml_element(&start.name) {
                    return None;
                }
                open.push(MathmlNode {
                    name: start.name.clone(),
                    attributes: start.attributes.clone(),
                    ..MathmlNode::default()
                });
            }
            Tag::Close(name) => {
                let node = open.pop().filter(|node| node.name == *name)?;
                open.last_mut()?.children.push(node);
            }
            Tag::Text(text) => open.last_mut()?.text.push_str(text),
            Tag::Comment(_) | Tag::Declaration(_) => {}
        }
    }
    let mut root = open.pop().filter(|_| open.is_empty())?;
    (root.children.len() == 1).then(|| root.children.remove(0))
}

fn is_mathml_element(name: &str) -> bool {
    name.starts_with('m') || matches!(name, "annotation" | "annotation-xml" | "none" | "semantics")
}

fn tex_annotation(node: &MathmlNode) -> Option<String> {
    let is_tex = node.name == "annotation"
        && node
            .attributes
            .iter()
            .any(|(name, value)| name == "encoding" && value == "application/x-tex");
    if is_tex {
        return Some(node.text.clone());
    }
    node.children.iter().find_map(tex_annotation)
}

#[cfg(test)]
mod tests {
    use super::join_url;

    #[test]
    fn references_resolve_against_the_base() {
        let base = "http://ex.com/d/e?q";
        for (reference, expected) in [
            ("x.html#a", "http://ex.com/d/x.html#a"),
            ("../x", "http://ex.com/x"),
            ("/abs", "http://ex.com/abs"),
            ("//h/p", "http://h/p"),
            ("#f", "http://ex.com/d/e#f"),
            ("mailto:x", "mailto:x"),
        ] {
            assert_eq!(join_url(base, reference), expected);
        }
        assert_eq!(join_url("c/", "d"), "c/d");
        assert_eq!(join_url("http://ex.com", "d"), "http://ex.com/d");
    }
}
