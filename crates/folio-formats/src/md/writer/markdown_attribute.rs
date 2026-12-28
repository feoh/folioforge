//! Raw HTML blocks that open an element, marked for `markdown_attribute`.
use crate::common::decode_entity;

/// A piece of HTML, as a lenient tokenizer sees it.
enum Token {
    Text(String),
    /// The contents of a script or style, which have no markup.
    RawText(String),
    Comment(String),
    Close(String),
    Open {
        name: String,
        attributes: Vec<(String, String)>,
        closes_itself: bool,
        /// Whether the text goes on after the tag.
        ends: bool,
    },
}

/// Add `markdown="1"` to the last tag of raw HTML if that opens an element.
/// The tags are then written anew; other raw HTML stays as it is.
pub(super) fn with_markdown_attribute(raw: &str) -> String {
    let mut tokens = tokens(raw);
    let last = tokens
        .iter_mut()
        .rev()
        .find(|token| !matches!(token, Token::Text(_) | Token::RawText(_)));
    let Some(Token::Open {
        attributes,
        closes_itself: false,
        ..
    }) = last
    else {
        return raw.to_owned();
    };
    attributes.retain(|(name, _)| name != "markdown");
    attributes.insert(0, ("markdown".into(), "1".into()));
    tokens.iter().map(written).collect()
}

/// Whether raw HTML ends inside a tag, which then takes the line ends behind it.
pub(super) fn ends_in_tag(raw: &str) -> bool {
    matches!(tokens(raw).last(), Some(Token::Open { ends: false, .. }))
}

fn written(token: &Token) -> String {
    match token {
        Token::Text(text) => escape(text),
        Token::RawText(source) | Token::Comment(source) => source.clone(),
        Token::Close(name) => format!("</{name}>"),
        Token::Open {
            name,
            attributes,
            closes_itself,
            ..
        } => {
            let mut out = format!("<{name}");
            for (name, value) in attributes {
                out.push(' ');
                out.push_str(name);
                if !value.is_empty() {
                    if !name.is_empty() {
                        out.push('=');
                    }
                    out.push_str(&format!("\"{}\"", escape(value)));
                }
            }
            out.push_str(if name.starts_with('?') {
                " ?>"
            } else if *closes_itself {
                " />"
            } else {
                ">"
            });
            out
        }
    }
}

fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn decoded(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        if let Some((text, length)) = decode_entity(rest) {
            out.push_str(&text);
            rest = &rest[length..];
        } else {
            out.push('&');
            rest = &rest[1..];
            // These names also count without their semicolon.
            for (name, text) in [("amp", "&"), ("lt", "<"), ("gt", ">"), ("quot", "\"")] {
                if let Some(after) = rest.strip_prefix(name) {
                    out.pop();
                    out.push_str(text);
                    rest = after;
                    break;
                }
            }
        }
    }
    out.push_str(rest);
    out
}

fn tokens(source: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        if let Some(data) = rest.strip_prefix("<![CDATA[") {
            let (data, after) = data.split_once("]]>").unwrap_or((data, ""));
            tokens.push(Token::Text(data.to_owned()));
            rest = after;
        } else if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(rest.len(), |start| start + 3);
            tokens.push(Token::Comment(rest[..end].to_owned()));
            rest = &rest[end..];
        } else if closes_tag(rest) {
            let (tag, after) = open_tag(&rest[2..]);
            if let Token::Open { name, .. } = tag {
                tokens.push(Token::Close(name));
            }
            rest = after;
        } else if opens_tag(rest) {
            let (tag, after) = open_tag(&rest[1..]);
            // The contents of these elements are no markup.
            let raw_name = match &tag {
                Token::Open { name, .. } if matches!(name.as_str(), "script" | "style") => {
                    Some(format!("</{name}"))
                }
                _ => None,
            };
            tokens.push(tag);
            rest = after;
            if let Some(name) = raw_name {
                let end = rest.find(&name).unwrap_or(rest.len());
                tokens.push(Token::RawText(rest[..end].to_owned()));
                rest = &rest[end..];
            }
        } else {
            let end = rest
                .char_indices()
                .skip(1)
                .find(|(at, _)| {
                    let rest = &rest[*at..];
                    opens_tag(rest)
                        || closes_tag(rest)
                        || rest.starts_with("<!--")
                        || rest.starts_with("<![CDATA[")
                })
                .map_or(rest.len(), |(at, _)| at);
            tokens.push(Token::Text(decoded(&rest[..end])));
            rest = &rest[end..];
        }
    }
    tokens
}

fn closes_tag(source: &str) -> bool {
    source
        .strip_prefix("</")
        .is_some_and(|name| name.starts_with(char::is_alphabetic))
}

fn opens_tag(source: &str) -> bool {
    source.strip_prefix('<').is_some_and(|rest| {
        rest.strip_prefix(['?', '!'])
            .unwrap_or(rest)
            .starts_with(char::is_alphabetic)
    })
}

/// The tag whose name starts here, and what follows it.
fn open_tag(source: &str) -> (Token, &str) {
    let instruction = source.starts_with('?');
    let separates =
        |ch: char| ch.is_whitespace() || ch == '/' || ch == '>' || instruction && ch == '?';
    let start = source.chars().next().map_or(0, char::len_utf8);
    let end = source[start..]
        .find(separates)
        .map_or(source.len(), |end| start + end);
    let (name, mut rest) = source.split_at(end);
    let mut attributes = Vec::new();
    let mut closes_itself = false;
    let mut ends = true;
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix('>') {
            rest = after;
            break;
        }
        if let Some(after) = rest.strip_prefix("/>") {
            closes_itself = !instruction;
            rest = after;
            break;
        }
        let Some(first) = rest.chars().next() else {
            ends = false;
            break;
        };
        if separates(first) {
            rest = &rest[1..];
            continue;
        }
        if first == '"' || first == '\'' {
            let (value, after) = quoted(rest, first);
            attributes.push((String::new(), value));
            rest = after;
            continue;
        }
        let start = first.len_utf8();
        let end = rest[start..]
            .find(|ch| separates(ch) || ch == '=')
            .map_or(rest.len(), |end| start + end);
        let attribute = rest[..end].to_owned();
        rest = &rest[end..];
        let mut value = String::new();
        if let Some(after) = rest.trim_start().strip_prefix('=') {
            let after = after.trim_start();
            (value, rest) = match after.chars().next() {
                Some(mark @ ('"' | '\'')) => quoted(after, mark),
                _ => {
                    let end = after
                        .find(|ch: char| {
                            ch.is_whitespace() || ch == '>' || instruction && ch == '?'
                        })
                        .unwrap_or(after.len());
                    (decoded(&after[..end]), &after[end..])
                }
            };
        }
        attributes.push((attribute, value));
    }
    (
        Token::Open {
            name: name.to_owned(),
            attributes,
            closes_itself,
            ends,
        },
        rest,
    )
}

/// The value between quotation marks at the start, and what follows it.
fn quoted(source: &str, mark: char) -> (String, &str) {
    let source = &source[1..];
    match source.split_once(mark) {
        Some((value, after)) => (decoded(value), after),
        None => (decoded(source), ""),
    }
}

#[cfg(test)]
mod tests {
    use super::with_markdown_attribute;

    #[test]
    fn only_a_last_tag_that_opens_an_element_is_marked() {
        for (raw, expected) in [
            ("<?p", "<?p markdown=\"1\" ?>"),
            ("<div a='x>y' b>t", "<div markdown=\"1\" a=\"x&gt;y\" b>t"),
            ("<br/><div>", "<br /><div markdown=\"1\">"),
            ("<div><br/>", "<div><br/>"),
            ("<div a='x'></div>", "<div a='x'></div>"),
            ("<div markdown=0", "<div markdown=\"1\">"),
        ] {
            assert_eq!(with_markdown_attribute(raw), expected, "{raw:?}");
        }
    }
}
