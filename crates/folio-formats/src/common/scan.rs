//! Lexical scanners shared by the CommonMark block and inline parsers.
use super::attributes::parse_attributes;
use super::entities::NAMED_ENTITIES;
use crate::tiki::identifiers::{haskell_is_space, is_alpha_num, is_later_letter, is_mark};
use folio_core::model::Attr;

const MAX_LABEL_LENGTH: usize = 999;
const MAX_PAREN_DEPTH: usize = 32;

#[derive(Clone, Debug)]
pub(super) struct LinkRefDefinition {
    pub label: String,
    pub url: String,
    pub title: String,
    pub attr: Attr,
}

/// Case-fold and collapse whitespace so labels compare as the spec requires.
pub(super) fn normalize_label(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .to_uppercase()
        .to_lowercase()
}

/// A footnote label can contain blanks, but cannot cross a source line.
pub(super) fn footnote_label(text: &str) -> Option<(&str, usize)> {
    let body = text.strip_prefix("[^")?;
    let close = body.find(['[', ']', '\n'])?;
    let label = &body[..close];
    (body.as_bytes()[close] == b']' && !label.trim().is_empty()).then_some((label, close + 3))
}

pub(super) fn is_ascii_punctuation(ch: char) -> bool {
    ch.is_ascii_punctuation()
}

/// The punctuation class used for emphasis flanking includes any character
/// outside the letter, number, mark and whitespace classes, those of a newer
/// Unicode version than elsewhere.
pub(super) fn is_punctuation(ch: char) -> bool {
    !is_alpha_num(ch) && !is_mark(ch) && !is_later_letter(ch) && !is_unicode_whitespace(ch)
}

pub(super) fn is_unicode_whitespace(ch: char) -> bool {
    haskell_is_space(ch)
}

/// Decode one entity or numeric character reference starting at `&`.
pub(crate) fn decode_entity(text: &str) -> Option<(String, usize)> {
    let body = text.strip_prefix('&')?;
    if let Some(numeric) = body.strip_prefix('#') {
        let (digits, radix, prefix) = match numeric.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16, 1),
            None => (numeric, 10, 0),
        };
        let max = if radix == 16 { 6 } else { 7 };
        let count = digits.chars().take_while(|ch| ch.is_digit(radix)).count();
        if count == 0 || count > max || !digits[count..].starts_with(';') {
            return None;
        }
        let value = u32::from_str_radix(&digits[..count], radix).ok()?;
        let ch = if value == 0 {
            '\u{fffd}'
        } else {
            char::from_u32(value).unwrap_or('\u{fffd}')
        };
        return Some((ch.to_string(), 1 + 1 + prefix + count + 1));
    }
    let count = body.chars().take_while(char::is_ascii_alphanumeric).count();
    if count == 0 || !body[count..].starts_with(';') {
        return None;
    }
    let name = &body[..count];
    let index = NAMED_ENTITIES
        .binary_search_by(|(candidate, _)| (*candidate).cmp(name))
        .ok()?;
    Some((NAMED_ENTITIES[index].1.to_owned(), 1 + count + 1))
}

/// Rebase a parsed CommonMark link/image URL without accessing the filesystem.
/// Keep the caller's source path spelling and leave escapes, query and hash intact.
pub(crate) fn rebase_target(directory: &str, url: &mut String) {
    let bytes = url.as_bytes();
    if url.is_empty()
        || url.starts_with(['/', '#'])
        || (bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && matches!(bytes.get(1..3), Some([b':', b'/' | b'\\'])))
        || url.split_once(':').is_some_and(|(scheme, _)| {
            matches!(
                scheme.to_ascii_lowercase().as_str(),
                "about"
                    | "apt"
                    | "blob"
                    | "cid"
                    | "data"
                    | "dict"
                    | "dns"
                    | "doi"
                    | "file"
                    | "ftp"
                    | "geo"
                    | "git"
                    | "gopher"
                    | "http"
                    | "https"
                    | "im"
                    | "imap"
                    | "irc"
                    | "ircs"
                    | "isbn"
                    | "javascript"
                    | "ldap"
                    | "magnet"
                    | "mailto"
                    | "mid"
                    | "news"
                    | "nfs"
                    | "nntp"
                    | "pop"
                    | "redis"
                    | "rsync"
                    | "rtsp"
                    | "sftp"
                    | "sip"
                    | "sips"
                    | "skype"
                    | "smb"
                    | "sms"
                    | "ssh"
                    | "svn"
                    | "tel"
                    | "telnet"
                    | "tftp"
                    | "urn"
                    | "view-source"
                    | "webcal"
                    | "ws"
                    | "wss"
                    | "xmpp"
            )
        })
    {
        return;
    }
    *url = if directory.ends_with('/') {
        format!("{directory}{url}")
    } else {
        format!("{directory}/{url}")
    };
}

/// Resolve backslash escapes and entity references in link destinations and titles.
pub(super) fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(ch) = text[index..].chars().next() {
        if ch == '\\'
            && let Some(next) = text[index + 1..].chars().next()
            && is_ascii_punctuation(next)
        {
            out.push(next);
            index += 2;
            continue;
        }
        if ch == '&'
            && let Some((decoded, consumed)) = decode_entity(&text[index..])
        {
            out.push_str(&decoded);
            index += consumed;
            continue;
        }
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

/// Parse `[label]` at the start of `text`, returning the raw label and bytes consumed.
pub(super) fn parse_link_label(text: &str) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'[') {
        return None;
    }
    let mut index = 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' if index + 1 < bytes.len() => index += 2,
            b'[' => return None,
            b']' => {
                let label = &text[1..index];
                if label.len() > MAX_LABEL_LENGTH || label.trim().is_empty() {
                    return None;
                }
                return Some((label, index + 1));
            }
            _ => index += 1,
        }
    }
    None
}

/// Parse a link destination; returns the unescaped URL and bytes consumed.
pub(super) fn parse_link_destination(text: &str) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    if bytes.first() == Some(&b'<') {
        let mut index = 1;
        while index < bytes.len() {
            match bytes[index] {
                b'\\' if index + 1 < bytes.len() => index += 2,
                b'\n' | b'<' => return None,
                b'>' => return Some((unescape(&text[1..index]), index + 1)),
                _ => index += 1,
            }
        }
        return None;
    }
    let mut depth = 0usize;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\'
                if bytes
                    .get(index + 1)
                    .is_some_and(|next| next.is_ascii_punctuation()) =>
            {
                index += 2;
            }
            b'(' => {
                depth += 1;
                if depth > MAX_PAREN_DEPTH {
                    return None;
                }
                index += 1;
            }
            b')' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
                index += 1;
            }
            byte if byte <= b' ' || byte == 0x7f => break,
            _ => index += 1,
        }
    }
    if index == 0 || depth != 0 {
        return None;
    }
    Some((unescape(&text[..index]), index))
}

/// Parse a link title in `"…"`, `'…'` or `(…)` form.
pub(super) fn parse_link_title(text: &str) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let close = match bytes.first()? {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let mut index = 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' if index + 1 < bytes.len() => index += 2,
            b'(' if close == b')' => return None,
            byte if byte == close => {
                let title = text[1..index]
                    .split('\n')
                    .enumerate()
                    .map(|(line, part)| {
                        if line > 0 {
                            part.trim_start_matches(' ')
                        } else {
                            part
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                return Some((unescape(&title), index + 1));
            }
            b'\n'
                if text[index + 1..]
                    .split('\n')
                    .next()
                    .is_some_and(|line| line.trim().is_empty()) =>
            {
                return None;
            }
            _ => index += 1,
        }
    }
    None
}

/// Skip spaces/tabs and at most one line ending.
pub(super) fn skip_spaces_and_newline(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut index = 0;
    while matches!(bytes.get(index), Some(b' ' | b'\t')) {
        index += 1;
    }
    if bytes.get(index) == Some(&b'\n') {
        index += 1;
        while matches!(bytes.get(index), Some(b' ' | b'\t')) {
            index += 1;
        }
    }
    index
}

fn skip_spaces(text: &str) -> usize {
    text.len() - text.trim_start_matches([' ', '\t']).len()
}

fn at_line_end(text: &str) -> Option<usize> {
    let spaces = skip_spaces(text);
    match text.as_bytes().get(spaces) {
        None => Some(spaces),
        Some(b'\n') => Some(spaces + 1),
        _ => None,
    }
}

/// Parse one link reference definition at the start of paragraph text.
pub(super) fn parse_link_reference_definition(
    text: &str,
    attributes: bool,
) -> Option<(LinkRefDefinition, usize)> {
    let indent = text.bytes().take_while(|byte| *byte == b' ').count();
    if indent > 3 {
        return None;
    }
    let (label, length) = parse_link_label(&text[indent..])?;
    let mut index = indent + length;
    if text.as_bytes().get(index) != Some(&b':') {
        return None;
    }
    index += 1;
    index += skip_spaces_and_newline(&text[index..]);
    let (url, consumed) = parse_link_destination(&text[index..])?;
    index += consumed;
    let after_destination = index;
    let separator = skip_spaces_and_newline(&text[index..]);
    if separator > 0
        && let Some((title, consumed)) = parse_link_title(&text[index + separator..])
        && let Some((attr, end)) = reference_end(&text[index + separator + consumed..], attributes)
    {
        return Some((
            LinkRefDefinition {
                label: label.to_owned(),
                url,
                title,
                attr,
            },
            index + separator + consumed + end,
        ));
    }
    let (attr, end) = reference_end(&text[after_destination..], attributes)?;
    Some((
        LinkRefDefinition {
            label: label.to_owned(),
            url,
            title: String::new(),
            attr,
        },
        after_destination + end,
    ))
}

fn reference_end(text: &str, attributes: bool) -> Option<(Attr, usize)> {
    let spaces = skip_spaces(text);
    if attributes && let Some((attr, length)) = parse_attributes(&text[spaces..]) {
        let consumed = spaces + length;
        return Some((attr, consumed + at_line_end(&text[consumed..])?));
    }
    Some((Attr::empty(), at_line_end(text)?))
}

fn tag_name_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) {
        return 0;
    }
    bytes
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'-')
        .count()
}

fn html_whitespace_len(text: &str) -> usize {
    text.len() - text.trim_start_matches([' ', '\t', '\n']).len()
}

/// Length of a complete HTML open tag at the start of `text`.
pub(super) fn html_open_tag(text: &str) -> Option<usize> {
    let rest = text.strip_prefix('<')?;
    let name = tag_name_len(rest);
    if name == 0 {
        return None;
    }
    let mut index = 1 + name;
    loop {
        let whitespace = html_whitespace_len(&text[index..]);
        let after = &text[index + whitespace..];
        if after.starts_with("/>") {
            return Some(index + whitespace + 2);
        }
        if after.starts_with('>') {
            return Some(index + whitespace + 1);
        }
        if whitespace == 0 {
            return None;
        }
        let attribute = attribute_len(after)?;
        index += whitespace + attribute;
    }
}

fn attribute_len(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if !bytes
        .first()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'_' | b':'))
    {
        return None;
    }
    let mut index = bytes
        .iter()
        .take_while(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-')
        })
        .count();
    let whitespace = html_whitespace_len(&text[index..]);
    if bytes.get(index + whitespace) != Some(&b'=') {
        return Some(index);
    }
    index += whitespace + 1;
    index += html_whitespace_len(&text[index..]);
    match bytes.get(index)? {
        quote @ (b'"' | b'\'') => {
            let close = text[index + 1..].find(*quote as char)?;
            Some(index + 1 + close + 1)
        }
        _ => {
            let value = bytes[index..]
                .iter()
                .take_while(|byte| {
                    !matches!(
                        byte,
                        b' ' | b'\t' | b'\n' | b'"' | b'\'' | b'=' | b'<' | b'>' | b'`'
                    )
                })
                .count();
            (value > 0).then_some(index + value)
        }
    }
}

/// Length of an HTML closing tag at the start of `text`.
pub(super) fn html_closing_tag(text: &str) -> Option<usize> {
    let rest = text.strip_prefix("</")?;
    let name = tag_name_len(rest);
    if name == 0 {
        return None;
    }
    let index = 2 + name;
    let whitespace = html_whitespace_len(&text[index..]);
    (text.as_bytes().get(index + whitespace) == Some(&b'>')).then_some(index + whitespace + 1)
}

/// Length of inline raw HTML (tag, comment, processing instruction, declaration, CDATA).
pub(super) fn inline_html(text: &str) -> Option<usize> {
    if let Some(length) = html_open_tag(text).or_else(|| html_closing_tag(text)) {
        return Some(length);
    }
    if let Some(rest) = text.strip_prefix("<!--") {
        if rest.starts_with('>') {
            return Some(5);
        }
        if rest.starts_with("->") {
            return Some(6);
        }
        return rest.find("-->").map(|end| 4 + end + 3);
    }
    if let Some(rest) = text.strip_prefix("<?") {
        return rest.find("?>").map(|end| 2 + end + 2);
    }
    if let Some(rest) = text.strip_prefix("<![CDATA[") {
        return rest.find("]]>").map(|end| 9 + end + 3);
    }
    if let Some(rest) = text.strip_prefix("<!")
        && rest.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
    {
        return rest.find('>').map(|end| 2 + end + 1);
    }
    None
}

/// Length of a `<scheme:…>` or `<email>` autolink, with the link destination.
pub(super) fn autolink(text: &str) -> Option<(String, String, usize)> {
    let rest = text.strip_prefix('<')?;
    let end = rest.find(['>', '<', ' ', '\t', '\n'])?;
    if rest.as_bytes()[end] != b'>' {
        return None;
    }
    let body = &rest[..end];
    if let Some((scheme, _)) = body.split_once(':')
        && (2..=32).contains(&scheme.len())
        && scheme.as_bytes()[0].is_ascii_alphabetic()
        && scheme
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-'))
        && !body.chars().any(char::is_control)
    {
        return Some((body.to_owned(), body.to_owned(), end + 2));
    }
    if is_email_autolink(body) {
        return Some((body.to_owned(), format!("mailto:{body}"), end + 2));
    }
    None
}

fn is_email_autolink(body: &str) -> bool {
    let Some((local, domain)) = body.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && local
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&byte))
        && !domain.is_empty()
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}
