//! Character-level scanners shared by DokuWiki inline rules: character
//! references, bare URIs and `<address>` e-mail autolinks. They mirror the
//! generic Pandoc 3.14 parsers the DokuWiki reader delegates to.
use super::entities::named_character_reference;

/// URI schemes recognised by Pandoc 3.14's bare-URI parser (matched
/// case-insensitively). Recovered by probing the pinned reference; see
/// `docs/dokuwiki-reader.md`.
static URI_SCHEMES: &[&str] = &[
    "aaa",
    "aaas",
    "about",
    "acap",
    "acct",
    "acr",
    "adiumxtra",
    "afp",
    "afs",
    "aim",
    "appdata",
    "apt",
    "attachment",
    "aw",
    "barion",
    "beshare",
    "bitcoin",
    "blob",
    "bolo",
    "browserext",
    "callto",
    "cap",
    "chrome",
    "chrome-extension",
    "cid",
    "coap",
    "coaps",
    "com-eventbrite-attendee",
    "content",
    "crid",
    "cvs",
    "data",
    "dav",
    "dict",
    "dis",
    "dlna-playcontainer",
    "dlna-playsingle",
    "dns",
    "dntp",
    "doi",
    "dtn",
    "dvb",
    "ed2k",
    "example",
    "facetime",
    "fax",
    "feed",
    "feedready",
    "file",
    "filesystem",
    "finger",
    "fish",
    "ftp",
    "gemini",
    "geo",
    "gg",
    "git",
    "gizmoproject",
    "go",
    "gopher",
    "graph",
    "gtalk",
    "h323",
    "ham",
    "hcp",
    "http",
    "https",
    "hxxp",
    "hxxps",
    "hydrazone",
    "iax",
    "icap",
    "icon",
    "im",
    "imap",
    "info",
    "iotdisco",
    "ipn",
    "ipp",
    "ipps",
    "irc",
    "irc6",
    "ircs",
    "iris",
    "iris.beep",
    "iris.lwz",
    "iris.xpc",
    "iris.xpcs",
    "isbn",
    "isostore",
    "itms",
    "jabber",
    "jar",
    "javascript",
    "jms",
    "keyparc",
    "lastfm",
    "ldap",
    "ldaps",
    "lvlt",
    "magnet",
    "mailserver",
    "mailto",
    "maps",
    "market",
    "message",
    "mid",
    "mms",
    "modem",
    "mongodb",
    "moz",
    "ms-access",
    "ms-browser-extension",
    "ms-drive-to",
    "ms-enrollment",
    "ms-excel",
    "ms-gamebarservices",
    "ms-getoffice",
    "ms-help",
    "ms-infopath",
    "ms-media-stream-id",
    "ms-officeapp",
    "ms-powerpoint",
    "ms-project",
    "ms-publisher",
    "ms-search-repair",
    "ms-secondary-screen-controller",
    "ms-secondary-screen-setup",
    "ms-settings",
    "ms-settings-airplanemode",
    "ms-settings-bluetooth",
    "ms-settings-camera",
    "ms-settings-cellular",
    "ms-settings-cloudstorage",
    "ms-settings-connectabledevices",
    "ms-settings-displays-topology",
    "ms-settings-emailandaccounts",
    "ms-settings-language",
    "ms-settings-location",
    "ms-settings-lock",
    "ms-settings-nfctransactions",
    "ms-settings-notifications",
    "ms-settings-power",
    "ms-settings-privacy",
    "ms-settings-proximity",
    "ms-settings-screenrotation",
    "ms-settings-wifi",
    "ms-settings-workplace",
    "ms-spd",
    "ms-sttoverlay",
    "ms-transit-to",
    "ms-virtualtouchpad",
    "ms-visio",
    "ms-walk-to",
    "ms-whiteboard",
    "ms-whiteboard-cmd",
    "ms-word",
    "msnim",
    "msrp",
    "msrps",
    "mtqp",
    "mumble",
    "mupdate",
    "mvn",
    "news",
    "nfs",
    "ni",
    "nih",
    "nntp",
    "notes",
    "ocf",
    "oid",
    "onenote",
    "onenote-cmd",
    "opaquelocktoken",
    "pack",
    "palm",
    "paparazzi",
    "pkcs11",
    "platform",
    "pmid",
    "pop",
    "pres",
    "prospero",
    "proxy",
    "psyc",
    "pwid",
    "qb",
    "query",
    "redis",
    "rediss",
    "reload",
    "res",
    "resource",
    "rmi",
    "rsync",
    "rtmfp",
    "rtmp",
    "rtsp",
    "rtsps",
    "rtspu",
    "secondlife",
    "service",
    "session",
    "sftp",
    "sgn",
    "shttp",
    "sieve",
    "sip",
    "sips",
    "skype",
    "smb",
    "sms",
    "smtp",
    "snews",
    "snmp",
    "soap.beep",
    "soap.beeps",
    "soldat",
    "spotify",
    "ssh",
    "steam",
    "stun",
    "stuns",
    "submit",
    "svn",
    "tag",
    "teamspeak",
    "tel",
    "teliaeid",
    "telnet",
    "tftp",
    "things",
    "thismessage",
    "tip",
    "tn3270",
    "tool",
    "turn",
    "turns",
    "tv",
    "udp",
    "unreal",
    "urn",
    "ut2004",
    "v-event",
    "vemmi",
    "ventrilo",
    "videotex",
    "view-source",
    "vnc",
    "wais",
    "webcal",
    "wpid",
    "ws",
    "wss",
    "wtai",
    "wyciwyg",
    "xcon",
    "xcon-userid",
    "xfire",
    "xmlrpc.beep",
    "xmlrpc.beeps",
    "xmpp",
    "xri",
    "ymsgr",
    "z39.50",
    "z39.50r",
    "z39.50s",
];

/// Haskell `isSpace`, used where Pandoc's parsers test `space`.
pub(super) fn is_haskell_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{a0}')
        || (ch > '\u{377}' && ch.is_whitespace())
}

/// `&name;`, `&#123;` or `&#x7b;` starting at `at`; returns the decoded text
/// and the index after the `;`.
pub(super) fn character_reference(chars: &[char], at: usize) -> Option<(String, usize)> {
    if chars.get(at) != Some(&'&') {
        return None;
    }
    let mut end = at + 1;
    while end < chars.len() && chars[end] != ';' {
        if matches!(chars[end], ' ' | '\t' | '\n' | '\r') {
            return None;
        }
        end += 1;
    }
    if end >= chars.len() || end == at + 1 {
        return None;
    }
    let name: String = chars[at + 1..end].iter().collect();
    decode_reference(&name).map(|text| (text, end + 1))
}

/// Decode the part of a character reference between `&` and `;`: a name, a
/// decimal number after `#` or a hexadecimal one after `#x`.
pub(crate) fn decode_reference(name: &str) -> Option<String> {
    if let Some(number) = name.strip_prefix('#') {
        let (digits, radix) = match number.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16),
            None => (number, 10),
        };
        if digits.is_empty() || !digits.chars().all(|ch| ch.is_digit(radix)) {
            return None;
        }
        let decoded = u32::from_str_radix(digits, radix)
            .ok()
            .filter(|code| *code != 0)
            .and_then(char::from_u32)
            .unwrap_or('\u{fffd}');
        return Some(decoded.to_string());
    }
    named_character_reference(name).map(str::to_owned)
}

/// Replace every decodable character reference in `text`.
///
/// Like Pandoc's `fromEntities`, a reference runs from `&` to the next
/// whitespace or `;`, and the `;` is optional.
fn from_entities(text: &str) -> String {
    let mut output = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        output.push_str(&rest[..start]);
        let reference = &rest[start..];
        let end = reference
            .find(|ch: char| ch == ';' || is_haskell_space(ch))
            .unwrap_or(reference.len());
        let name = &reference[1..end];
        match decode_reference(name).filter(|_| !name.is_empty()) {
            Some(decoded) => {
                output.push_str(&decoded);
                rest = &reference[end..];
                rest = rest.strip_prefix(';').unwrap_or(rest);
            }
            None => {
                output.push_str(&reference[..end]);
                rest = &reference[end..];
            }
        }
    }
    output.push_str(rest);
    output
}

/// `escapeURI`: percent-encode whitespace and characters that are unsafe in
/// a URI, leaving everything else (including non-ASCII) untouched.
pub(crate) fn escape_uri(text: &str) -> String {
    let mut output = String::new();
    for ch in text.chars() {
        if is_haskell_space(ch) || "<>|\"{}[]^`".contains(ch) {
            let mut buffer = [0; 4];
            for byte in ch.encode_utf8(&mut buffer).bytes() {
                output.push_str(&format!("%{byte:02X}"));
            }
        } else {
            output.push(ch);
        }
    }
    output
}

fn is_uri_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || "#$%+/@\\_-&=".contains(ch)
}

/// A bare URI with a known scheme. Returns `(source text, escaped URL, end)`.
pub(super) fn uri(chars: &[char], at: usize) -> Option<(String, String, usize)> {
    let mut end = at;
    while end < chars.len()
        && (chars[end].is_ascii_alphanumeric() || matches!(chars[end], '+' | '-' | '.'))
    {
        end += 1;
    }
    if end == at || chars.get(end) != Some(&':') {
        return None;
    }
    let scheme: String = chars[at..end].iter().collect();
    let lower = scheme.to_ascii_lowercase();
    if URI_SCHEMES.binary_search(&lower.as_str()).is_err() {
        return None;
    }
    let mut position = end + 1;
    if matches!(chars.get(position), Some('*' | '_' | ']')) {
        return None;
    }
    let mut body = String::new();
    while let Some((chunk, next)) = uri_chunk_between(chars, position, '(', ')')
        .or_else(|| uri_chunk_between(chars, position, '{', '}'))
        .or_else(|| uri_chunk_between(chars, position, '[', ']'))
        .or_else(|| uri_chunk(chars, position))
    {
        body.push_str(&chunk);
        position = next;
    }
    if body.is_empty() {
        return None;
    }
    if chars.get(position) == Some(&'/') {
        body.push('/');
        position += 1;
    }
    let text = format!("{scheme}:{}", from_entities(&body));
    let escaped = escape_uri(&text);
    Some((text, escaped, position))
}

fn uri_chunk_between(
    chars: &[char],
    at: usize,
    open: char,
    close: char,
) -> Option<(String, usize)> {
    if chars.get(at) != Some(&open) {
        return None;
    }
    let (chunk, next) = uri_chunk(chars, at + 1)?;
    (chars.get(next) == Some(&close)).then(|| (format!("{open}{chunk}{close}"), next + 1))
}

fn percent_escaped(chars: &[char], at: usize) -> Option<usize> {
    if chars.get(at) != Some(&'%') {
        return None;
    }
    let mut end = at + 1;
    while end < chars.len() && chars[end].is_ascii_hexdigit() {
        end += 1;
    }
    (end > at + 1).then_some(end)
}

fn uri_chunk(chars: &[char], at: usize) -> Option<(String, usize)> {
    let mut end = at;
    while end < chars.len() && is_uri_word_char(chars[end]) {
        end += 1;
    }
    if end > at {
        return Some((chars[at..end].iter().collect(), end));
    }
    if let Some(end) = percent_escaped(chars, at) {
        return Some((chars[at..end].iter().collect(), end));
    }
    if let Some(reference) = character_reference(chars, at) {
        return Some(reference);
    }
    let &first = chars.get(at)?;
    let punctuation_end = if first == ',' {
        let mut end = at;
        while chars.get(end) == Some(&',') {
            end += 1;
        }
        end
    } else if !is_haskell_space(first) && first != '<' && first != '>' {
        at + 1
    } else {
        return None;
    };
    let followed_by_word = chars
        .get(punctuation_end)
        .is_some_and(|ch| is_uri_word_char(*ch))
        || percent_escaped(chars, punctuation_end).is_some();
    followed_by_word.then(|| (chars[at..punctuation_end].iter().collect(), punctuation_end))
}

/// `local@domain` (the angle brackets are matched by the caller). Returns
/// `(address text, escaped mailto URL, end)`.
pub(super) fn email_address(chars: &[char], at: usize) -> Option<(String, String, usize)> {
    const WORD_PUNCTUATION: &str = "!\"#$%&'*+-/=?^_`{|}~;";
    let mut position = at;
    let word = |position: &mut usize| -> bool {
        if !chars.get(*position).is_some_and(|ch| ch.is_alphanumeric()) {
            return false;
        }
        *position += 1;
        while chars
            .get(*position)
            .is_some_and(|ch| ch.is_alphanumeric() || WORD_PUNCTUATION.contains(*ch))
        {
            *position += 1;
        }
        true
    };
    if !word(&mut position) {
        return None;
    }
    loop {
        let mut next = position;
        if chars.get(next) == Some(&'.') {
            next += 1;
            if word(&mut next) {
                position = next;
                continue;
            }
        }
        break;
    }
    let mailbox_end = position;
    if chars.get(position) != Some(&'@') {
        return None;
    }
    position += 1;
    let subdomain = |position: &mut usize| -> bool {
        let start = *position;
        loop {
            match chars.get(*position) {
                Some(ch) if ch.is_alphanumeric() => *position += 1,
                Some('-')
                    if chars
                        .get(*position + 1)
                        .is_some_and(|next| next.is_alphanumeric()) =>
                {
                    *position += 1
                }
                _ => break,
            }
        }
        *position > start
    };
    if !subdomain(&mut position) {
        return None;
    }
    loop {
        let mut next = position;
        if chars.get(next) == Some(&'.') {
            next += 1;
            if subdomain(&mut next) {
                position = next;
                continue;
            }
        }
        break;
    }
    let mailbox: String = chars[at..mailbox_end].iter().collect();
    let domain: String = chars[mailbox_end + 1..position].iter().collect();
    let full = from_entities(&format!("{mailbox}@{domain}"));
    let url = escape_uri(&format!("mailto:{full}"));
    Some((full, url, position))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(text: &str) -> Vec<char> {
        text.chars().collect()
    }

    #[test]
    fn schemes_are_sorted_for_binary_search() {
        assert!(URI_SCHEMES.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(
            NAMED_CHARACTER_REFERENCES
                .windows(2)
                .all(|pair| pair[0].0.as_bytes() < pair[1].0.as_bytes())
        );
    }

    #[test]
    fn uri_excludes_trailing_punctuation_and_balances_brackets() {
        let source = chars("http://x.org/a(b)c. ");
        let (text, url, end) = uri(&source, 0).unwrap();
        assert_eq!(
            (text.as_str(), url.as_str(), end),
            ("http://x.org/a(b)c", "http://x.org/a(b)c", 18)
        );
        let source = chars("http://x.org/[a] ");
        assert_eq!(uri(&source, 0).unwrap().1, "http://x.org/%5Ba%5D");
        assert!(uri(&chars("foo://bar"), 0).is_none());
        assert!(uri(&chars("http:**x"), 0).is_none());
    }

    #[test]
    fn character_references_decode_named_and_numeric_forms() {
        assert_eq!(character_reference(&chars("&amp;"), 0).unwrap().0, "&");
        assert_eq!(character_reference(&chars("&#X41;"), 0).unwrap().0, "A");
        assert_eq!(
            character_reference(&chars("&#0;"), 0).unwrap().0,
            "\u{fffd}"
        );
        assert!(character_reference(&chars("&nosuch;"), 0).is_none());
        assert!(character_reference(&chars("&amp x"), 0).is_none());
    }

    #[test]
    fn email_addresses_follow_reference_word_rules() {
        let source = chars("a.b-c+d@ex-ample.co.uk>");
        let (text, url, _) = email_address(&source, 0).unwrap();
        assert_eq!(text, "a.b-c+d@ex-ample.co.uk");
        assert_eq!(url, "mailto:a.b-c+d@ex-ample.co.uk");
        assert!(email_address(&chars("-a@b>"), 0).is_none());
        let (_, _, end) = email_address(&chars("a@b--c>"), 0).unwrap();
        assert_eq!(end, 3);
    }
}
