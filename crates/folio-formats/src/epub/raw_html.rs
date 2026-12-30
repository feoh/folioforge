//! Raw HTML in book chapters: serialized again, with addresses of media
//! replaced.

use crate::html::{decode_text, markup::escape_text};
use std::borrow::Cow;

/// Elements written as `<x />` when they are empty.
const MINIMIZED: &[&str] = &["br", "hr", "img", "link", "meta", "path", "rect", "use"];
const WITH_MEDIA: &[&str] = &["img", "video", "audio", "source"];

struct StartTag<'a> {
    name: &'a str,
    attributes: Vec<(&'a str, String)>,
    is_closed: bool,
}

/// Serialize `source` again. `replace` gives the new address of a medium.
pub(super) fn rewrite(source: &str, replace: &mut dyn FnMut(&str) -> String) -> String {
    let mut output = String::with_capacity(source.len());
    let mut rest = source;
    while !rest.is_empty() {
        let text_end = rest.find('<').unwrap_or(rest.len());
        output.push_str(&escape_raw_text(&decode_text(&rest[..text_end])));
        rest = &rest[text_end..];
        if rest.is_empty() {
            break;
        }
        rest = markup(rest, replace, &mut output);
    }
    output
}

/// The identifiers that elements in raw HTML have.
pub(super) fn identifiers(source: &str) -> Vec<String> {
    let mut identifiers = Vec::new();
    let mut rest = source;
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        if let Some(length) = declaration_length(rest) {
            rest = &rest[length..];
        } else if let Some((tag, after)) = start_tag(rest) {
            identifiers.extend(
                tag.attributes
                    .into_iter()
                    .filter(|(name, value)| *name == "id" && !value.is_empty())
                    .map(|(_, value)| value),
            );
            rest = after;
        } else {
            rest = &rest[1..];
        }
    }
    identifiers
}

/// Length of a comment, declaration or processing instruction.
fn declaration_length(source: &str) -> Option<usize> {
    let end = if source.starts_with("<!--") {
        source.find("-->").map(|end| end + 3)
    } else if source.starts_with("<!") || source.starts_with("<?") {
        source.find('>').map(|end| end + 1)
    } else {
        return None;
    };
    Some(end.unwrap_or(source.len()))
}

fn markup<'s>(
    source: &'s str,
    replace: &mut dyn FnMut(&str) -> String,
    output: &mut String,
) -> &'s str {
    if let Some(section) = source.strip_prefix("<![CDATA[") {
        let (text, rest) = section.split_once("]]>").unwrap_or((section, ""));
        output.push_str(&escape_raw_text(text));
        return rest;
    }
    if let Some(comment) = source.strip_prefix("<!--") {
        let (content, rest) = comment.split_once("-->").unwrap_or((comment, ""));
        output.push_str("<!--");
        output.push_str(content);
        output.push_str("-->");
        return rest;
    }
    if let Some(instruction) = source.strip_prefix("<?")
        && instruction
            .chars()
            .next()
            .is_some_and(|character| character.is_alphabetic() || matches!(character, ':' | '_'))
    {
        let (content, rest) = instruction.split_once("?>").unwrap_or((instruction, ""));
        output.push_str("<?");
        output.push_str(content.trim_end());
        output.push_str(" ?>");
        return rest;
    }
    if let Some(length) = declaration_length(source) {
        output.push_str(&source[..length]);
        return &source[length..];
    }
    if let Some(body) = source.strip_prefix("</") {
        let (name, rest) = body.split_once('>').unwrap_or((body, ""));
        output.push_str(&format!("</{}>", name.trim_end()));
        return rest;
    }
    let Some((mut tag, rest)) = start_tag(source) else {
        output.push_str("&lt;");
        return &source[1..];
    };
    if WITH_MEDIA.contains(&tag.name) {
        replace_media(&mut tag, replace);
    }
    output.push('<');
    output.push_str(tag.name);
    for (name, value) in &tag.attributes {
        output.push(' ');
        output.push_str(name);
        if !value.is_empty() {
            output.push_str(&format!("=\"{}\"", escape_raw_text(value)));
        }
    }
    let end = format!("</{}>", tag.name);
    let (is_closed, rest) = match rest.strip_prefix(&end) {
        Some(after) if !tag.is_closed && MINIMIZED.contains(&tag.name) => (true, after),
        _ => (tag.is_closed, rest),
    };
    if is_closed && MINIMIZED.contains(&tag.name) {
        output.push_str(" />");
        return rest;
    }
    output.push('>');
    if is_closed {
        output.push_str(&end);
    } else if matches!(tag.name, "script" | "style") {
        let length = rest.find(&end).unwrap_or(rest.len());
        output.push_str(&rest[..length]);
        return &rest[length..];
    }
    rest
}

/// Addresses that change move to the end of the tag. Those of an element with
/// the attribute `data-external` stay, whatever its value.
fn replace_media(tag: &mut StartTag<'_>, replace: &mut dyn FnMut(&str) -> String) {
    if tag
        .attributes
        .iter()
        .any(|(name, _)| *name == "data-external")
    {
        return;
    }
    for name in ["src", "poster"] {
        let address = tag
            .attributes
            .iter()
            .find(|(other, _)| *other == name)
            .map(|(_, value)| value.clone());
        let Some(address) = address else {
            continue;
        };
        tag.attributes.retain(|(other, _)| *other != name);
        if !address.is_empty() {
            tag.attributes.push((name, replace(&address)));
        }
    }
}

fn start_tag(source: &str) -> Option<(StartTag<'_>, &str)> {
    let body = source.strip_prefix('<')?;
    if !body.starts_with(|first: char| first.is_ascii_alphabetic()) {
        return None;
    }
    let is_end =
        |character: char| character.is_whitespace() || matches!(character, '/' | '>' | '=');
    let name_end = body
        .find(|character: char| character.is_whitespace() || matches!(character, '/' | '>'))
        .unwrap_or(body.len());
    let mut tag = StartTag {
        name: &body[..name_end],
        attributes: Vec::new(),
        is_closed: false,
    };
    let mut rest = &body[name_end..];
    loop {
        rest = rest.trim_start();
        match rest.chars().next() {
            None => return Some((tag, "")),
            Some('>') => return Some((tag, &rest[1..])),
            Some('/') => {
                tag.is_closed = true;
                rest = &rest[1..];
                continue;
            }
            Some(_) => tag.is_closed = false,
        }
        let name_end = rest
            .char_indices()
            .skip(1)
            .find(|(_, character)| is_end(*character))
            .map_or(rest.len(), |(index, _)| index);
        let name = &rest[..name_end];
        rest = rest[name_end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            (value, rest) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    after[1..].split_once(quote).unwrap_or((&after[1..], ""))
                }
                _ => after.split_at(
                    after
                        .find(|character: char| character.is_whitespace() || character == '>')
                        .unwrap_or(after.len()),
                ),
            };
        }
        tag.attributes.push((name, decode_text(value)));
    }
}

fn escape_raw_text(text: &str) -> Cow<'_, str> {
    if text.contains(['&', '<', '>', '"', '\'']) {
        Cow::Owned(
            escape_text(text)
                .replace('"', "&quot;")
                .replace('\'', "&#39;"),
        )
    } else {
        Cow::Borrowed(text)
    }
}

#[cfg(test)]
mod tests {
    use super::{identifiers, rewrite};

    fn moved(source: &str) -> String {
        rewrite(source, &mut |address| format!("m/{address}"))
    }

    #[test]
    fn media_addresses_change_and_the_rest_is_kept() {
        for (source, expected) in [
            ("<img src='a.png' id=x/>", "<img id=\"x/\" src=\"m/a.png\">"),
            ("<img src='a.png' />", "<img src=\"m/a.png\" />"),
            (
                "<video poster=p src=v></video>",
                "<video src=\"m/v\" poster=\"m/p\"></video>",
            ),
            (
                "<img src=a.png data-external='0'><img src=b.png>",
                "<img src=\"a.png\" data-external=\"0\"><img src=\"m/b.png\">",
            ),
            ("<object data=\"x\">", "<object data=\"x\">"),
            ("a &lt; \"b\" <3", "a &lt; &quot;b&quot; &lt;3"),
            ("<style>a > b</style>", "<style>a > b</style>"),
            ("<!-- <img src=a> -->", "<!-- <img src=a> -->"),
        ] {
            assert_eq!(moved(source), expected);
        }
    }

    #[test]
    fn comments_and_processing_instructions_are_closed_and_serialized_like_pandoc() {
        for (source, expected) in [
            ("<!-- comment", "<!-- comment-->"),
            ("<!-- comment -->", "<!-- comment -->"),
            ("<?p", "<?p ?>"),
            ("<?p payload", "<?p payload ?>"),
            ("<?p?>", "<?p ?>"),
            ("<?p payload?>", "<?p payload ?>"),
        ] {
            assert_eq!(moved(source), expected);
        }
    }

    #[test]
    fn unterminated_markup_ends_with_the_source() {
        for source in ["<", "</", "<!--", "<a", "<a b='", "<script>x", "<é", "<a é"] {
            moved(source);
            identifiers(source);
        }
    }

    #[test]
    fn identifiers_are_found_in_tags_only() {
        assert_eq!(
            identifiers("<p id=a>id=b<!-- <p id=c> --><b class=x id='d'>"),
            ["a", "d"]
        );
    }
}
