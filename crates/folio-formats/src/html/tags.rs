//! HTML source as a flat stream of tags, the way the reader consumes it.

/// One start tag with lower-case names and decoded attribute values.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Open {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    /// Whether an element without content was written as `<x/>`.
    pub is_closed: bool,
}

impl Open {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn has_role(&self, role: &str) -> bool {
        self.attribute("role") == Some(role)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Tag {
    Open(Open),
    Close(String),
    Text(String),
    Comment(String),
    Declaration(String),
}

/// Elements that never have content, so `<br/>` is only a start tag.
const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// DocBook elements that Pandoc treats as block-level in HTML and Markdown.
const DOCBOOK_BLOCK_ELEMENTS: &[&str] = &[
    "bibliolist",
    "calloutlist",
    "caution",
    "classsynopsis",
    "cmdsynopsis",
    "epigraph",
    "equation",
    "example",
    "formalpara",
    "funcsynopsis",
    "glosslist",
    "important",
    "informalequation",
    "informalexample",
    "informalfigure",
    "informaltable",
    "itemizedlist",
    "literallayout",
    "mediaobject",
    "msgset",
    "note",
    "orderedlist",
    "para",
    "procedure",
    "programlisting",
    "programlistingco",
    "qandaset",
    "screen",
    "screenco",
    "screenshot",
    "segmentedlist",
    "sidebar",
    "simpara",
    "simplelist",
    "synopsis",
    "task",
    "tip",
    "variablelist",
    "warning",
];

pub(super) fn is_docbook_block_element(name: &str) -> bool {
    DOCBOOK_BLOCK_ELEMENTS.contains(&name)
}

pub(super) fn tokenize(source: &str) -> Vec<Tag> {
    tokenize_each(source, |_, _| {})
}

/// Where each tag of [`tokenize`] starts in the source.
pub(super) fn tag_starts(source: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    let tags = tokenize_each(source, |count, start| starts.resize(count, start));
    starts.resize(tags.len(), source.len());
    starts
}

/// Calls `read` after each piece of the source, with the number of tags so far
/// and the start of the piece.
fn tokenize_each(source: &str, mut read: impl FnMut(usize, usize)) -> Vec<Tag> {
    let mut tags = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        let start = source.len() - rest.len();
        let Some(open) = rest.find('<') else {
            push_text(&mut tags, &decode_text(rest));
            read(tags.len(), start);
            break;
        };
        if open > 0 {
            push_text(&mut tags, &decode_text(&rest[..open]));
            rest = &rest[open..];
            read(tags.len(), start);
        }
        rest = markup(rest, &mut tags);
        read(tags.len(), start + open);
    }
    tags
}

fn push_text(tags: &mut Vec<Tag>, text: &str) {
    if let Some(Tag::Text(last)) = tags.last_mut() {
        last.push_str(text);
    } else {
        tags.push(Tag::Text(text.to_owned()));
    }
}

/// Read the markup at the start of `source` and return what follows it.
fn markup<'s>(source: &'s str, tags: &mut Vec<Tag>) -> &'s str {
    if let Some(comment) = source.strip_prefix("<!--") {
        for empty in [">", "->"] {
            if let Some(rest) = comment.strip_prefix(empty) {
                tags.push(Tag::Comment(String::new()));
                return rest;
            }
        }
        let (text, rest) = comment.split_once("-->").unwrap_or((comment, ""));
        tags.push(Tag::Comment(text.to_owned()));
        return rest;
    }
    if let Some(section) = source.strip_prefix("<![CDATA[") {
        let (text, rest) = section.split_once("]]>").unwrap_or((section, ""));
        push_text(tags, text);
        return rest;
    }
    if let Some(rest) = source.strip_prefix("<!>") {
        tags.push(Tag::Comment(String::new()));
        return rest;
    }
    if let Some(body) = source.strip_prefix("<!") {
        let Some(end) = body.find('>') else {
            return "";
        };
        let length = 2 + end + 1;
        tags.push(Tag::Declaration(source[..length].to_owned()));
        return &source[length..];
    }
    if let Some(body) = source.strip_prefix("<?") {
        if !body.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
            push_text(tags, "<");
            return &source[1..];
        }
        let Some(end) = processing_instruction_end(body) else {
            return "";
        };
        let length = 2 + end;
        tags.push(Tag::Declaration(source[..length].to_owned()));
        return &source[length..];
    }
    let (body, is_close) = match source.strip_prefix("</") {
        Some(body) => (body, true),
        None => (&source[1..], false),
    };
    if !body.starts_with(|first: char| first.is_ascii_alphabetic()) {
        if is_close {
            return body.split_once('>').map_or("", |(_, rest)| rest);
        }
        push_text(tags, "<");
        return body;
    }
    let name_end = body
        .find(|character: char| character.is_whitespace() || matches!(character, '/' | '>'))
        .unwrap_or(body.len());
    let name = body[..name_end].to_ascii_lowercase();
    let name = name.rsplit(':').next().unwrap_or_default().to_owned();
    if is_close {
        tags.push(Tag::Close(name));
        return body[name_end..]
            .split_once('>')
            .map_or("", |(_, rest)| rest);
    }
    let (attributes, self_closing, rest) = read_attributes(&body[name_end..]);
    let is_void = VOID_ELEMENTS.contains(&name.as_str());
    tags.push(Tag::Open(Open {
        name: name.clone(),
        attributes,
        is_closed: self_closing && is_void,
    }));
    if self_closing {
        if !is_void {
            tags.push(Tag::Close(name));
        }
        return rest;
    }
    if matches!(name.as_str(), "script" | "style") {
        let end = find_end_tag(rest, &name).unwrap_or(rest.len());
        if end > 0 {
            tags.push(Tag::Text(rest[..end].to_owned()));
        }
        return &rest[end..];
    }
    rest
}

fn processing_instruction_end(source: &str) -> Option<usize> {
    if source
        .get(..3)
        .is_some_and(|name| name.eq_ignore_ascii_case("php"))
    {
        let mut quote = None;
        for (at, ch) in source.char_indices() {
            if let Some(mark) = quote {
                if ch == mark {
                    quote = None;
                }
            } else if matches!(ch, '\'' | '"') {
                quote = Some(ch);
            } else if ch == '?' && source[at + 1..].starts_with('>') {
                return Some(at + 2);
            }
        }
        return None;
    }
    source.find('>').map(|end| end + 1)
}

fn find_end_tag(source: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = source[from..].find("</") {
        let at = from + found;
        let candidate = source.get(at + 2..at + 2 + name.len());
        if candidate.is_some_and(|text| text.eq_ignore_ascii_case(name)) {
            return Some(at);
        }
        from = at + 2;
    }
    None
}

type Attributes = Vec<(String, String)>;

/// Read attributes up to the end of a tag. Also tells whether the tag closes
/// itself, and what follows it.
fn read_attributes(source: &str) -> (Attributes, bool, &str) {
    let mut attributes = Vec::new();
    let mut rest = source;
    let mut self_closing = false;
    loop {
        rest = rest.trim_start();
        let Some(first) = rest.chars().next() else {
            return (attributes, false, "");
        };
        match first {
            '>' => return (attributes, self_closing, &rest[1..]),
            '/' => {
                self_closing = true;
                rest = &rest[1..];
                continue;
            }
            _ => self_closing = false,
        }
        let name_end = rest
            .char_indices()
            .skip(1)
            .find(|(_, character)| {
                character.is_whitespace() || matches!(character, '/' | '>' | '=')
            })
            .map_or(rest.len(), |(index, _)| index);
        let name = rest[..name_end].to_ascii_lowercase();
        rest = rest[name_end..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let raw;
            (raw, rest) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    after[1..].split_once(quote).unwrap_or((&after[1..], ""))
                }
                _ => {
                    let end = after
                        .find(|character: char| character.is_whitespace() || character == '>')
                        .unwrap_or(after.len());
                    after.split_at(end)
                }
            };
            value = decode_text(raw);
        }
        attributes.push((name, value));
    }
}

/// Replace character references. A known name may lack its semicolon when
/// nothing that could belong to a longer name follows.
pub(crate) fn decode_text(source: &str) -> String {
    let mut decoded = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(index) = rest.find('&') {
        decoded.push_str(&rest[..index]);
        rest = &rest[index..];
        let (text, length) = character_reference(rest).unwrap_or_else(|| ("&".to_owned(), 1));
        decoded.push_str(&text);
        rest = &rest[length..];
    }
    decoded.push_str(rest);
    decoded
}

fn character_reference(source: &str) -> Option<(String, usize)> {
    let body = &source[1..];
    let (text, end) = if let Some(number) = body.strip_prefix('#') {
        let (digits, radix, start) = match number.strip_prefix(['x', 'X']) {
            Some(digits) => (digits, 16, 3),
            None => (number, 10, 2),
        };
        let count = digits
            .bytes()
            .take_while(|byte| char::from(*byte).is_digit(radix))
            .count();
        if count == 0 {
            return None;
        }
        let code = u32::from_str_radix(&digits[..count], radix).unwrap_or(u32::MAX);
        (numeric_character(code).to_string(), start + count)
    } else {
        let count = body.bytes().take_while(u8::is_ascii_alphanumeric).count();
        let text = crate::common::named_entity(&body[..count])?;
        (text.to_owned(), 1 + count)
    };
    let length = end + usize::from(source[end..].starts_with(';'));
    Some((text, length))
}

fn numeric_character(code: u32) -> char {
    // References to C1 controls mean the Windows-1252 characters there.
    const WINDOWS_1252: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match code {
        0x80..=0x9f => WINDOWS_1252[(code - 0x80) as usize],
        0x110000.. => '?',
        _ => char::from_u32(code).unwrap_or('\u{fffd}'),
    }
}

/// Write a start tag without its closing bracket.
fn start_tag(open: &Open, output: &mut String) {
    output.push('<');
    output.push_str(&open.name);
    for (name, value) in &open.attributes {
        output.push(' ');
        output.push_str(name);
        if value.is_empty() {
            continue;
        }
        output.push_str("=\"");
        output.push_str(&super::markup::escape_attribute(value));
        output.push('"');
    }
}

/// Serialize a tag that stands alone. One that closes itself becomes two.
pub(super) fn render_separately(tag: &Tag) -> Vec<String> {
    let Tag::Open(open) = tag else {
        return vec![render(std::slice::from_ref(tag))];
    };
    let mut start = String::new();
    start_tag(open, &mut start);
    start.push('>');
    let end = open.is_closed.then(|| format!("</{}>", open.name));
    std::iter::once(start).chain(end).collect()
}

/// Serialize tags again, for formats that keep the markup itself.
pub(super) fn render(tags: &[Tag]) -> String {
    /// Elements written as `<x />` when they are empty.
    const MINIMIZED: &[&str] = &["br", "hr", "img", "link", "meta", "path", "rect", "use"];
    let mut output = String::new();
    let mut index = 0;
    while let Some(tag) = tags.get(index) {
        let is_raw_text = matches!(index.checked_sub(1).and_then(|last| tags.get(last)),
            Some(Tag::Open(open)) if matches!(open.name.as_str(), "script" | "style"));
        index += 1;
        match tag {
            Tag::Text(text) if is_raw_text => output.push_str(text),
            Tag::Text(text) => output.push_str(&super::markup::escape_text(text)),
            Tag::Comment(text) => {
                output.push_str("<!--");
                output.push_str(text);
                output.push_str("-->");
            }
            Tag::Declaration(_) => {}
            Tag::Close(name) => {
                output.push_str("</");
                output.push_str(name);
                output.push('>');
            }
            Tag::Open(open) => {
                start_tag(open, &mut output);
                let is_void = VOID_ELEMENTS.contains(&open.name.as_str());
                let closes = tags.get(index) == Some(&Tag::Close(open.name.clone()));
                if MINIMIZED.contains(&open.name.as_str()) && (closes || is_void) {
                    output.push_str(" />");
                    index += usize::from(closes);
                } else {
                    output.push('>');
                }
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::{Open, Tag, tokenize};

    fn open(name: &str, attributes: &[(&str, &str)]) -> Tag {
        Tag::Open(Open {
            name: name.into(),
            attributes: attributes
                .iter()
                .map(|(name, value)| ((*name).into(), (*value).into()))
                .collect(),
            is_closed: false,
        })
    }

    #[test]
    fn tags_attributes_and_references_are_decoded() {
        assert_eq!(
            tokenize("<DIV A b=c d = e/f T='&lt;&copy=1'>1 < 2 &amp &notit; &#150;</o:p>"),
            [
                open("div", &[("a", ""), ("b", "c"), ("d", "e/f"), ("t", "<©=1")]),
                Tag::Text("1 < 2 & &notit; –".into()),
                Tag::Close("p".into()),
            ]
        );
    }

    #[test]
    fn unterminated_markup_ends_with_the_source() {
        for source in [
            "<",
            "</",
            "<!--",
            "<!",
            "<a",
            "<a b",
            "<a b='",
            "<script>x",
            "&#",
            "&",
        ] {
            tokenize(source);
        }
        assert_eq!(tokenize("a<b"), [Tag::Text("a".into()), open("b", &[])]);
    }

    #[test]
    fn declarations_split_at_their_markup_end() {
        assert_eq!(
            tokenize("<?pi a>b?>"),
            [Tag::Declaration("<?pi a>".into()), Tag::Text("b?>".into())]
        );
        assert_eq!(tokenize("<!X>"), [Tag::Declaration("<!X>".into())]);
        assert_eq!(tokenize("<!>"), [Tag::Comment(String::new())]);
        assert_eq!(
            tokenize("<!DOCTYPE html>"),
            [Tag::Declaration("<!DOCTYPE html>".into())]
        );
        assert_eq!(tokenize("<?>"), [Tag::Text("<?>".into())]);
        assert_eq!(tokenize("<? x>"), [Tag::Text("<? x>".into())]);
        assert_eq!(tokenize("<![CDATA[z]]>"), [Tag::Text("z".into())]);
    }

    #[test]
    fn scripts_are_not_markup() {
        assert_eq!(
            tokenize("<script>a<b></script>"),
            [
                open("script", &[]),
                Tag::Text("a<b>".into()),
                Tag::Close("script".into())
            ]
        );
    }
}
