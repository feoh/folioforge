//! URI recognition used by the vimwiki dialect.
//!
//! Pandoc decides whether a wiki link target is external with `isURI`: an
//! RFC 3986 absolute URI (optionally with fragment) whose scheme is in its
//! known-scheme set. Bare URIs and e-mail addresses in running text use
//! Pandoc's lenient `uri` and `emailAddress` parsers. All three are mirrored
//! here so link targets are classified and escaped independently of labels.

/// IANA and common unofficial URI schemes recognized by Pandoc 3.14.
const SCHEMES: &[&str] = &[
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
    "isostore",
    "itms",
    "jabber",
    "jar",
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
    "ms-project",
    "ms-powerpoint",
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
    "pop",
    "pres",
    "prospero",
    "proxy",
    "pwid",
    "psyc",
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
    "vnc",
    "view-source",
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
    "doi",
    "gemini",
    "isbn",
    "javascript",
    "pmid",
];

fn known_scheme(scheme: &str) -> bool {
    SCHEMES
        .iter()
        .any(|known| known.eq_ignore_ascii_case(scheme))
}

/// Pandoc's `isURI`: a strict RFC 3986 URI with a known scheme. Non-ASCII
/// characters are accepted as if percent-encoded; ASCII spaces are not.
pub(super) fn is_uri(text: &str) -> bool {
    let encoded: String = text
        .chars()
        .map(|ch| {
            if ch.is_ascii() {
                ch.to_string()
            } else {
                "%41".to_owned()
            }
        })
        .collect();
    let text = encoded.as_str();
    let bytes = text.as_bytes();
    let Some(colon) = text.find(':') else {
        return false;
    };
    let scheme = &text[..colon];
    if !scheme
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic())
        || !scheme
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        || !known_scheme(scheme)
    {
        return false;
    }
    let mut at = colon + 1;
    if text[at..].starts_with("//") {
        at += 2;
        let authority_end = text[at..]
            .find(['/', '?', '#'])
            .map_or(text.len(), |offset| at + offset);
        if !valid_authority(&text[at..authority_end]) {
            return false;
        }
        at = authority_end;
    }
    // Path characters, then an optional query and fragment.
    let mut section = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'?' if section == 0 => section = 1,
            b'#' if section < 2 => section = 2,
            b'/' => {}
            b'?' if section > 0 => {}
            b'%' => {
                if !(bytes.get(at + 1).is_some_and(u8::is_ascii_hexdigit)
                    && bytes.get(at + 2).is_some_and(u8::is_ascii_hexdigit))
                {
                    return false;
                }
                at += 2;
            }
            byte if is_pchar(byte) => {}
            _ => return false,
        }
        at += 1;
    }
    true
}

fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

fn is_sub_delim(byte: u8) -> bool {
    matches!(
        byte,
        b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'='
    )
}

fn is_pchar(byte: u8) -> bool {
    is_unreserved(byte) || is_sub_delim(byte) || matches!(byte, b':' | b'@')
}

fn valid_pct_run(text: &str, extra: impl Fn(u8) -> bool) -> bool {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte == b'%' {
            if !(bytes.get(at + 1).is_some_and(u8::is_ascii_hexdigit)
                && bytes.get(at + 2).is_some_and(u8::is_ascii_hexdigit))
            {
                return false;
            }
            at += 3;
            continue;
        }
        if !(is_unreserved(byte) || is_sub_delim(byte) || extra(byte)) {
            return false;
        }
        at += 1;
    }
    true
}

fn valid_authority(authority: &str) -> bool {
    let (userinfo, host_port) = match authority.rfind('@') {
        Some(at) => (Some(&authority[..at]), &authority[at + 1..]),
        None => (None, authority),
    };
    if userinfo.is_some_and(|info| !valid_pct_run(info, |byte| byte == b':')) {
        return false;
    }
    let (host, port) = if let Some(rest) = host_port.strip_prefix('[') {
        let Some(close) = rest.find(']') else {
            return false;
        };
        let literal = &rest[..close];
        if literal.is_empty()
            || !literal
                .bytes()
                .all(|byte| is_unreserved(byte) || is_sub_delim(byte) || byte == b':')
        {
            return false;
        }
        (None, &rest[close + 1..])
    } else {
        match host_port.find(':') {
            Some(at) => (Some(&host_port[..at]), &host_port[at..]),
            None => (Some(host_port), ""),
        }
    };
    if host.is_some_and(|host| !valid_pct_run(host, |_| false)) {
        return false;
    }
    port.is_empty()
        || (port.starts_with(':') && port[1..].bytes().all(|byte| byte.is_ascii_digit()))
}

/// Pandoc's `escapeURI`: percent-encode whitespace and URI-unsafe ASCII.
pub(super) fn escape_uri(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if super::dialect::is_haskell_space(ch)
            || matches!(
                ch,
                '<' | '>' | '|' | '"' | '{' | '}' | '[' | ']' | '^' | '`'
            )
        {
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

/// Longest known scheme that prefixes `chars` case-insensitively.
fn scheme_prefix(chars: &[char]) -> Option<usize> {
    SCHEMES
        .iter()
        .filter(|scheme| {
            scheme.len() <= chars.len()
                && scheme
                    .chars()
                    .zip(chars)
                    .all(|(expected, actual)| actual.to_ascii_lowercase() == expected)
        })
        .map(|scheme| scheme.len())
        .max()
}

fn is_uri_word_char(ch: char) -> bool {
    matches!(
        ch,
        '#' | '$' | '%' | '+' | '/' | '@' | '\\' | '_' | '-' | '&' | '='
    ) || ch.is_alphanumeric()
}

fn percent_escaped(chars: &[char], at: usize) -> Option<usize> {
    if chars.get(at) != Some(&'%') {
        return None;
    }
    let digits = chars[at + 1..]
        .iter()
        .take_while(|ch| ch.is_ascii_hexdigit())
        .count();
    (digits > 0).then_some(1 + digits)
}

/// One `uriChunk`; returns its length.
fn uri_chunk(chars: &[char], at: usize) -> Option<usize> {
    let words = chars[at..]
        .iter()
        .take_while(|ch| is_uri_word_char(**ch))
        .count();
    if words > 0 {
        return Some(words);
    }
    if let Some(length) = percent_escaped(chars, at) {
        return Some(length);
    }
    let punct = match chars.get(at) {
        Some(',') => chars[at..].iter().take_while(|ch| **ch == ',').count(),
        Some(ch) if !super::dialect::is_haskell_space(*ch) && *ch != '<' && *ch != '>' => 1,
        _ => return None,
    };
    let next = at + punct;
    let followed = chars.get(next).is_some_and(|ch| is_uri_word_char(*ch))
        || percent_escaped(chars, next).is_some();
    followed.then_some(punct)
}

fn uri_chunk_between(chars: &[char], at: usize, open: char, close: char) -> Option<usize> {
    if chars.get(at) != Some(&open) {
        return None;
    }
    let inner = uri_chunk(chars, at + 1)?;
    (chars.get(at + 1 + inner) == Some(&close)).then_some(inner + 2)
}

/// Pandoc's bare `uri` parser. Returns consumed length, original text and
/// escaped target.
pub(super) fn bare_uri(chars: &[char]) -> Option<(usize, String, String)> {
    let scheme = scheme_prefix(chars)?;
    if chars.get(scheme) != Some(&':') {
        return None;
    }
    let mut at = scheme + 1;
    if matches!(chars.get(at), Some('*' | '_' | ']')) {
        return None;
    }
    let start = at;
    loop {
        let length = uri_chunk_between(chars, at, '(', ')')
            .or_else(|| uri_chunk_between(chars, at, '{', '}'))
            .or_else(|| uri_chunk_between(chars, at, '[', ']'))
            .or_else(|| uri_chunk(chars, at));
        match length {
            Some(length) => at += length,
            None => break,
        }
    }
    if at == start {
        return None;
    }
    if chars.get(at) == Some(&'/') {
        at += 1;
    }
    let original = from_entities(&chars[..at].iter().collect::<String>());
    let escaped = escape_uri(&original);
    Some((at, original, escaped))
}

/// Named character references decoded in bare URIs and e-mail addresses.
/// Pandoc consults the full HTML5 table; other names are kept literally
/// (documented in `docs/vimwiki-reader.md`).
const NAMED_ENTITIES: &[(&str, char)] = &[
    ("AMP", '&'),
    ("GT", '>'),
    ("LT", '<'),
    ("QUOT", '"'),
    ("amp", '&'),
    ("apos", '\''),
    ("gt", '>'),
    ("lt", '<'),
    ("nbsp", '\u{a0}'),
    ("quot", '"'),
];

fn lookup_entity(name: &str) -> Option<char> {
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
            .filter(|value| *value != 0)
            .and_then(char::from_u32)
            .unwrap_or('\u{fffd}');
        return Some(decoded);
    }
    NAMED_ENTITIES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, ch)| *ch)
}

/// Pandoc's `fromEntities`: `&name` up to a space or `;` (which is dropped
/// when present) is replaced when it names a character reference.
fn from_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let entity = &rest[amp..];
        let end = entity
            .char_indices()
            .skip(1)
            .find(|(_, ch)| super::dialect::is_haskell_space(*ch) || *ch == ';')
            .map_or(entity.len(), |(index, _)| index);
        match lookup_entity(&entity[1..end]) {
            Some(ch) => {
                out.push(ch);
                rest = &entity[end..];
                rest = rest.strip_prefix(';').unwrap_or(rest);
            }
            None => {
                out.push_str(&entity[..end]);
                rest = &entity[end..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn is_email_punct(ch: char) -> bool {
    "!\"#$%&'*+-/=?^_{|}~;".contains(ch)
}

/// Pandoc's bare `emailAddress` parser.
pub(super) fn email_address(chars: &[char]) -> Option<(usize, String, String)> {
    let email_word = |at: usize| -> Option<usize> {
        if !chars.get(at)?.is_alphanumeric() {
            return None;
        }
        Some(
            1 + chars[at + 1..]
                .iter()
                .take_while(|ch| ch.is_alphanumeric() || is_email_punct(**ch))
                .count(),
        )
    };
    let subdomain = |at: usize| -> Option<usize> {
        let mut end = at;
        loop {
            match chars.get(end) {
                Some(ch) if ch.is_alphanumeric() => end += 1,
                Some('-') if chars.get(end + 1).is_some_and(|ch| ch.is_alphanumeric()) => end += 1,
                _ => break,
            }
        }
        (end > at).then_some(end - at)
    };
    let mut at = email_word(0)?;
    while chars.get(at) == Some(&'.') {
        match email_word(at + 1) {
            Some(length) => at += 1 + length,
            None => break,
        }
    }
    if chars.get(at) != Some(&'@') {
        return None;
    }
    at += 1;
    at += subdomain(at)?;
    while chars.get(at) == Some(&'.') {
        match subdomain(at + 1) {
            Some(length) => at += 1 + length,
            None => break,
        }
    }
    let original = from_entities(&chars[..at].iter().collect::<String>());
    let escaped = escape_uri(&format!("mailto:{original}"));
    Some((at, original, escaped))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(text: &str) -> Vec<char> {
        text.chars().collect()
    }

    #[test]
    fn strict_uri_requires_known_scheme_and_valid_syntax() {
        assert!(is_uri("https://example.com/a?b#c"));
        assert!(is_uri("mailto:a@b.c"));
        assert!(!is_uri("foo:bar"));
        assert!(!is_uri("Page"));
        assert!(!is_uri("http://a b"));
        assert!(!is_uri("http://a:b"));
    }

    #[test]
    fn bare_uri_excludes_trailing_punctuation_and_balances_parentheses() {
        let (length, original, _) = bare_uri(&chars("http://a.com/x_(y). z")).unwrap();
        assert_eq!(original, "http://a.com/x_(y)");
        assert_eq!(length, original.chars().count());
        let (_, original, escaped) = bare_uri(&chars("http://d.org/a|b ")).unwrap();
        assert_eq!(original, "http://d.org/a|b");
        assert_eq!(escaped, "http://d.org/a%7Cb");
        assert!(bare_uri(&chars("http:*x*")).is_none());
    }

    #[test]
    fn email_address_stops_before_trailing_dot() {
        let (_, original, escaped) = email_address(&chars("x.y@z.com.")).unwrap();
        assert_eq!(original, "x.y@z.com");
        assert_eq!(escaped, "mailto:x.y@z.com");
    }
}
