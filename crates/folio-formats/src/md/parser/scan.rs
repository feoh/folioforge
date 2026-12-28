//! Lexical helpers over borrowed text. Every function is a pure look-up that
//! returns byte lengths, so callers decide whether to advance.
use crate::common::decode_entity;
use crate::html::is_docbook_block_element;

/// Elements that only occur at block level.
const BLOCK_TAGS: &[&str] = &[
    "?xml",
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "canvas",
    "caption",
    "case",
    "center",
    "col",
    "colgroup",
    "dd",
    "default",
    "details",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frameset",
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
    "isindex",
    "li",
    "main",
    "menu",
    "meta",
    "nav",
    "noframes",
    "ol",
    "output",
    "p",
    "pre",
    "script",
    "section",
    "summary",
    "switch",
    "table",
    "tbody",
    "td",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "ul",
];
/// Elements accepted at either level.
const EITHER_TAGS: &[&str] = &[
    "applet", "area", "audio", "button", "del", "embed", "iframe", "ins", "map", "noscript",
    "object", "progress", "source", "style", "svg", "track", "video",
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum TagKind {
    Open,
    Close,
    Comment,
    /// `<?...?>`, `<!...>` and CDATA sections.
    Declaration,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Tag {
    pub kind: TagKind,
    pub name: String,
    /// The name as written.
    pub source_name: String,
    pub attributes: Vec<(String, String)>,
    pub self_closing: bool,
    pub length: usize,
}

impl Tag {
    pub fn is_open(&self, name: &str) -> bool {
        self.kind == TagKind::Open && self.name == name
    }

    pub fn is_close(&self, name: &str) -> bool {
        self.kind == TagKind::Close && self.name == name
    }

    pub fn is_block(&self) -> bool {
        match self.kind {
            TagKind::Open | TagKind::Close => {
                !self.is_inline() || EITHER_TAGS.contains(&self.name.as_str())
            }
            TagKind::Comment | TagKind::Declaration => true,
        }
    }

    pub fn is_inline(&self) -> bool {
        match self.kind {
            TagKind::Open | TagKind::Close => {
                !BLOCK_TAGS.contains(&self.name.as_str()) && !is_docbook_block_element(&self.name)
            }
            TagKind::Comment => true,
            TagKind::Declaration => true,
        }
    }

    /// Write an opening tag with normalized quoting, dropping one attribute.
    pub fn render_without(&self, dropped: &str) -> String {
        let mut out = format!("<{}", self.source_name);
        for (key, value) in self.attributes.iter().filter(|(key, _)| key != dropped) {
            out.push(' ');
            out.push_str(key);
            if value.is_empty() {
                continue;
            }
            out.push_str("=\"");
            for ch in value.chars() {
                match ch {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '"' => out.push_str("&quot;"),
                    _ => out.push(ch),
                }
            }
            out.push('"');
        }
        out.push('>');
        out
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Length of a tag name; a colon must be followed by more of the name.
fn tag_name_length(text: &str) -> usize {
    let is_name = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_');
    text.char_indices()
        .find(|(index, ch)| {
            !(is_name(*ch)
                || (*ch == ':' && text[index + 1..].starts_with(|ch| is_name(ch) || ch == ':')))
        })
        .map_or(text.len(), |(index, _)| index)
}

fn skip_space(text: &str, at: usize) -> usize {
    at + (text[at..].len() - text[at..].trim_start().len())
}

/// Recognize one HTML tag, comment or declaration at the start of `text`.
pub(super) fn html_tag(text: &str) -> Option<Tag> {
    let rest = text.strip_prefix('<')?;
    let other = |kind, name: &str, length| {
        Some(Tag {
            kind,
            name: name.to_owned(),
            source_name: name.to_owned(),
            attributes: Vec::new(),
            self_closing: false,
            length,
        })
    };
    if let Some(body) = rest.strip_prefix("!--") {
        if body.starts_with('>') || body.starts_with("->") {
            return None;
        }
        return other(TagKind::Comment, "", 4 + body.find("-->")? + 3);
    }
    if let Some(body) = rest.strip_prefix('?') {
        if !body.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
            return None;
        }
        let name = if body.starts_with("xml") { "?xml" } else { "?" };
        return other(TagKind::Declaration, name, 2 + body.find('>')? + 1);
    }
    if rest.starts_with("![CDATA[") {
        return None;
    }
    let (kind, start) = if rest.starts_with('/') {
        (TagKind::Close, 2)
    } else {
        (TagKind::Open, 1)
    };
    if !text[start..].starts_with(|ch: char| ch.is_ascii_alphabetic()) {
        return None;
    }
    let mut at = start + tag_name_length(&text[start..]);
    let source_name = text[start..at].to_owned();
    let name = source_name.to_ascii_lowercase();
    let mut attributes = Vec::new();
    let mut self_closing = false;
    let mut adjacent_quoted = false;
    loop {
        let start = at;
        loop {
            at = skip_space(text, at);
            // A slash also comes between attributes.
            if !text[at..].starts_with('/') || text[at..].starts_with("/>") {
                break;
            }
            at += 1;
        }
        let separated = at > start;
        if text[at..].starts_with('>') {
            at += 1;
            break;
        }
        if text[at..].starts_with("/>") {
            self_closing = true;
            at += 2;
            break;
        }
        if !separated && !adjacent_quoted {
            return None;
        }
        adjacent_quoted = false;
        let key_length = text[at..]
            .find(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '-' | '_' | ':')))
            .unwrap_or(text.len() - at);
        if !text[at..].starts_with(char::is_alphabetic) {
            return None;
        }
        let key = text[at..at + key_length].to_owned();
        at += key_length;
        let equals = skip_space(text, at);
        if !text[equals..].starts_with('=') {
            attributes.push((key, String::new()));
            continue;
        }
        at = skip_space(text, equals + 1);
        let quote = text[at..].chars().next()?;
        let quoted = matches!(quote, '"' | '\'');
        let value = if quoted {
            let length = text[at + 1..].find(quote)?;
            let value = &text[at + 1..at + 1 + length];
            at += length + 2;
            value
        } else {
            let length = text[at..]
                .find(|ch: char| is_space(ch) || ch == '>')
                .unwrap_or(text.len() - at);
            let value = &text[at..at + length];
            at += length;
            value
        };
        adjacent_quoted = quoted;
        attributes.push((key, decode_references(value)));
    }
    Some(Tag {
        kind,
        name,
        source_name,
        attributes,
        self_closing,
        length: at,
    })
}

/// Balanced `<name>...</name>` starting at an opening tag; returns its length.
pub(super) fn html_balanced(text: &str) -> Option<usize> {
    let open = html_tag(text)?;
    if open.kind != TagKind::Open || open.self_closing {
        return None;
    }
    if matches!(open.name.as_str(), "script" | "style" | "textarea") {
        let mut at = open.length;
        loop {
            at += text[at..].find("</")?;
            if let Some(close) = html_tag(&text[at..])
                && close.is_close(&open.name)
            {
                return Some(at + close.length);
            }
            at += 2;
        }
    }
    let mut depth = 1usize;
    let mut at = open.length;
    loop {
        at += text[at..].find('<')?;
        let Some(tag) = html_tag(&text[at..]) else {
            at += 1;
            continue;
        };
        at += tag.length;
        if tag.is_close(&open.name) {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        } else if tag.is_open(&open.name) && !tag.self_closing {
            depth += 1;
        }
    }
}

/// Decode one character reference at `&`; returns the bytes consumed.
pub(super) fn character_reference(text: &str) -> Option<(String, usize)> {
    // CommonMark bounds the digits; this dialect accepts any number of them.
    if let Some(digits) = text.strip_prefix("&#")
        && let Some(length) = digits.find(|ch: char| !ch.is_ascii_digit())
        && length > 7
        && digits[length..].starts_with(';')
    {
        let decoded = digits[..length].parse().ok().and_then(char::from_u32);
        return Some((decoded.unwrap_or('\u{fffd}').to_string(), length + 3));
    }
    decode_entity(text)
}

pub(super) fn decode_references(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(ch) = text[at..].chars().next() {
        if ch == '&'
            && let Some((decoded, length)) = character_reference(&text[at..])
        {
            out.push_str(&decoded);
            at += length;
        } else {
            out.push(ch);
            at += ch.len_utf8();
        }
    }
    out
}

/// Percent-encode white space and the characters no URI may contain.
pub(super) fn escape_uri(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if is_space(ch) || "<>|\"{}[]^`".contains(ch) {
            let mut buffer = [0; 4];
            for byte in ch.encode_utf8(&mut buffer).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Case- and space-insensitive form of a reference label.
pub(super) fn normalize_label(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(super) fn spaces(text: &str) -> usize {
    text.bytes().take_while(|byte| *byte == b' ').count()
}

/// Length in bytes of the run of `ch` (ASCII) at the start of `text`.
pub(super) fn run(text: &str, ch: char) -> usize {
    text.chars().take_while(|next| *next == ch).count()
}

/// Blanks and line ends, but no other Unicode spaces.
pub(super) const BLANK: [char; 4] = [' ', '\t', '\n', '\r'];

/// What Haskell's `isSpace` accepts, which is what Pandoc tests: no-break and
/// other space separators, but not U+0085 or the line and paragraph separators.
pub(super) fn is_space(ch: char) -> bool {
    ch.is_whitespace() && !matches!(ch, '\u{85}' | '\u{2028}' | '\u{2029}')
}

#[cfg(test)]
mod tests {
    use super::html_tag;

    #[test]
    fn tags_with_loose_attributes_are_read_whole() {
        for tag in [
            "<b a=1\"2\">",
            "<b a=\\\"1,2\\\">",
            "<b a=\"1\"/b>",
            "<b / a>",
            "<b a=>",
            "</b a=1>",
        ] {
            let length = html_tag(&format!("{tag} x")).map(|tag| tag.length);
            assert_eq!(length, Some(tag.len()), "{tag}");
        }
        for text in ["<b a.b>", "<b _a>", "<b 1a>", "<b a@b>"] {
            assert!(html_tag(text).is_none(), "{text}");
        }
    }
}
