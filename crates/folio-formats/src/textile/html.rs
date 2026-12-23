//! Raw HTML tag recognition for the Textile reader.
//!
//! Pandoc's Textile reader accepts a single HTML tag (not a balanced element)
//! as a raw inline or raw block, depending on the tag name.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TagKind {
    Open,
    Close,
    Comment,
}

#[derive(Clone, Debug)]
pub(super) struct HtmlTag {
    pub kind: TagKind,
    /// Lower-cased tag name; empty for comments.
    pub name: String,
    pub attrs: Vec<(String, String)>,
    /// Number of source characters the tag spans.
    pub len: usize,
}

impl HtmlTag {
    pub fn is_block(&self) -> bool {
        match self.kind {
            TagKind::Comment => true,
            TagKind::Open | TagKind::Close => {
                self.name.starts_with('?')
                    || BLOCK_TAGS.contains(&self.name.as_str())
                    || BLOCK_OR_INLINE_TAGS.contains(&self.name.as_str())
            }
        }
    }

    pub fn is_inline(&self) -> bool {
        match self.kind {
            TagKind::Comment => true,
            TagKind::Open | TagKind::Close => {
                !self.name.starts_with('?') && !BLOCK_TAGS.contains(&self.name.as_str())
            }
        }
    }
}

/// HTML, DocBook and EPUB block-level tag names recognized by Pandoc.
const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "bibliolist",
    "blockquote",
    "body",
    "calloutlist",
    "canvas",
    "caption",
    "case",
    "caution",
    "center",
    "classsynopsis",
    "cmdsynopsis",
    "col",
    "colgroup",
    "dd",
    "default",
    "details",
    "dir",
    "div",
    "dl",
    "dt",
    "epigraph",
    "equation",
    "example",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "frameset",
    "form",
    "formalpara",
    "funcsynopsis",
    "glosslist",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "hr",
    "html",
    "important",
    "informalequation",
    "informalexample",
    "informalfigure",
    "informaltable",
    "isindex",
    "li",
    "itemizedlist",
    "literallayout",
    "main",
    "mediaobject",
    "menu",
    "meta",
    "msgset",
    "nav",
    "noframes",
    "note",
    "ol",
    "orderedlist",
    "output",
    "p",
    "para",
    "pre",
    "procedure",
    "programlisting",
    "programlistingco",
    "qandaset",
    "screen",
    "screenco",
    "screenshot",
    "section",
    "segmentedlist",
    "sidebar",
    "simpara",
    "simplelist",
    "summary",
    "switch",
    "style",
    "synopsis",
    "table",
    "task",
    "textarea",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tip",
    "title",
    "tr",
    "ul",
    "variablelist",
    "warning",
];

/// Tags that may start a raw block but are also accepted inline.
const BLOCK_OR_INLINE_TAGS: &[&str] = &[
    "applet", "area", "audio", "button", "del", "embed", "iframe", "ins", "map", "noscript",
    "object", "progress", "script", "source", "svg", "video",
];

/// HTML's ASCII whitespace: space, tab, line feed, form feed, carriage return.
fn is_html_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{c}' | '\r')
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic()
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == ':' || c == '-' || c == '_'
}

/// Recognize one HTML tag or comment starting at `pos`.
pub(super) fn scan(s: &[char], pos: usize) -> Option<HtmlTag> {
    if s.get(pos) != Some(&'<') {
        return None;
    }
    let mut at = pos + 1;
    if starts_with(s, at, "!--") {
        at += 3;
        while at < s.len() {
            if starts_with(s, at, "-->") {
                return Some(HtmlTag {
                    kind: TagKind::Comment,
                    name: String::new(),
                    attrs: Vec::new(),
                    len: at + 3 - pos,
                });
            }
            at += 1;
        }
        return None;
    }
    if s.get(at) == Some(&'?') {
        let name_start = at;
        at += 1;
        while at < s.len() && is_name_char(s[at]) {
            at += 1;
        }
        if at == name_start + 1 {
            return None;
        }
        let name: String = s[name_start..at].iter().collect();
        while at < s.len() && s[at] != '>' {
            at += 1;
        }
        if at >= s.len() {
            return None;
        }
        return Some(HtmlTag {
            kind: TagKind::Open,
            name: name.to_lowercase(),
            attrs: Vec::new(),
            len: at + 1 - pos,
        });
    }
    let closing = s.get(at) == Some(&'/');
    if closing {
        at += 1;
    }
    let name_start = at;
    if !s.get(at).is_some_and(|c| is_name_start(*c)) {
        return None;
    }
    while at < s.len() && is_name_char(s[at]) {
        at += 1;
    }
    let name: String = s[name_start..at].iter().collect::<String>().to_lowercase();
    if closing {
        while at < s.len() && is_html_space(s[at]) {
            at += 1;
        }
        if s.get(at) != Some(&'>') {
            return None;
        }
        return Some(HtmlTag {
            kind: TagKind::Close,
            name,
            attrs: Vec::new(),
            len: at + 1 - pos,
        });
    }
    let mut attrs = Vec::new();
    loop {
        let before_space = at;
        while at < s.len() && is_html_space(s[at]) {
            at += 1;
        }
        match s.get(at) {
            None => return None,
            Some('>') => break,
            Some('/') if s.get(at + 1) == Some(&'>') => {
                at += 1;
                break;
            }
            Some(_) if at == before_space => return None,
            Some(_) => {}
        }
        let attr_start = at;
        while at < s.len() && !is_html_space(s[at]) && !matches!(s[at], '=' | '>' | '/') {
            at += 1;
        }
        let attr_name: String = s[attr_start..at].iter().collect();
        let mut chars = attr_name.chars();
        if !chars.next().is_some_and(is_name_start) || !chars.all(is_name_char) {
            return None;
        }
        let mut value = String::new();
        let mut probe = at;
        while probe < s.len() && is_html_space(s[probe]) {
            probe += 1;
        }
        if s.get(probe) == Some(&'=') {
            at = probe + 1;
            while at < s.len() && is_html_space(s[at]) {
                at += 1;
            }
            match s.get(at) {
                Some(&quote @ ('"' | '\'')) => {
                    let value_start = at + 1;
                    at = value_start;
                    while at < s.len() && s[at] != quote {
                        at += 1;
                    }
                    if at >= s.len() {
                        return None;
                    }
                    value = s[value_start..at].iter().collect();
                    at += 1;
                }
                Some(_) => {
                    let value_start = at;
                    while at < s.len() && !is_html_space(s[at]) && s[at] != '>' {
                        at += 1;
                    }
                    value = s[value_start..at].iter().collect();
                }
                None => return None,
            }
        }
        attrs.push((attr_name.to_lowercase(), super::entities::decode(&value)));
    }
    Some(HtmlTag {
        kind: TagKind::Open,
        name,
        attrs,
        len: at + 1 - pos,
    })
}

pub(super) fn starts_with(s: &[char], pos: usize, text: &str) -> bool {
    for (at, expected) in (pos..).zip(text.chars()) {
        if s.get(at) != Some(&expected) {
            return false;
        }
    }
    true
}
