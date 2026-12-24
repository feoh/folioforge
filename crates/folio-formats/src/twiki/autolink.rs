//! Bare URI and e-mail recognition used by the TWiki `autoLink` rule.
//!
//! Mirrors Pandoc 3.14's shared `uri` and `emailAddress` parsers: a URI needs
//! a registered scheme, then word characters with interior punctuation; an
//! address is dot-separated words, `@`, and dot-separated subdomains. Both
//! scanners are pure: they return the end position, the visible text and the
//! escaped target, and never consume input on failure.
use super::entities::from_entities;
use crate::common::closing::AddressFree;

/// A recognized bare link: input end position, visible text, escaped URL.
pub(super) struct BareLink {
    pub end: usize,
    pub text: String,
    pub url: String,
}

/// The link at `start` in the text numbered `text`.
pub(super) fn scan(
    input: &[char],
    start: usize,
    text: usize,
    free: &mut AddressFree,
) -> Option<BareLink> {
    if let Some(link) = scan_uri(input, start) {
        return Some(link);
    }
    if !free.allows(text, start) {
        return None;
    }
    let link = scan_email(input, start);
    if link.is_none()
        && let Some(end) = email_words(input, start)
    {
        free.exclude(text, start, end);
    }
    link
}

fn scan_uri(input: &[char], start: usize) -> Option<BareLink> {
    let scheme_end = longest_scheme(input, start)?;
    let mut at = scheme_end;
    if input.get(at) != Some(&':') {
        return None;
    }
    at += 1;
    if matches!(input.get(at), Some('*' | '_' | ']')) {
        return None;
    }
    let body_start = at;
    let mut any = false;
    while let Some(end) = enclosed(input, at, '(', ')')
        .or_else(|| enclosed(input, at, '{', '}'))
        .or_else(|| enclosed(input, at, '[', ']'))
        .or_else(|| uri_chunk(input, at))
    {
        at = end;
        any = true;
    }
    if !any {
        return None;
    }
    if input.get(at) == Some(&'/') {
        at += 1;
    }
    let scheme: String = input[start..scheme_end].iter().collect();
    let body: String = input[body_start..at].iter().collect();
    let text = format!("{scheme}:{}", from_entities(&body));
    let url = escape_uri(&text);
    Some(BareLink { end: at, text, url })
}

fn longest_scheme(input: &[char], start: usize) -> Option<usize> {
    let mut best = None;
    let first = input.get(start)?.to_lowercase().next();
    for scheme in SCHEMES {
        if scheme.chars().next() != first {
            continue;
        }
        let length = scheme.chars().count();
        if start + length <= input.len()
            && scheme
                .chars()
                .zip(&input[start..start + length])
                .all(|(expected, actual)| actual.to_lowercase().eq(std::iter::once(expected)))
            && best.is_none_or(|best| start + length > best)
        {
            best = Some(start + length);
        }
    }
    best
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || "#$%+/@\\_-&=".contains(ch)
}

/// One `uriChunk`: a word run, or punctuation immediately followed by a word
/// character. (Pandoc's percent-escape and character-reference alternatives
/// start with `%` or `&`, which are already word characters.)
fn uri_chunk(input: &[char], at: usize) -> Option<usize> {
    let mut end = at;
    while input.get(end).copied().is_some_and(is_word_char) {
        end += 1;
    }
    if end > at {
        return Some(end);
    }
    let punct_end = if input.get(at) == Some(&',') {
        let mut end = at;
        while input.get(end) == Some(&',') {
            end += 1;
        }
        end
    } else if input
        .get(at)
        .is_some_and(|ch| !ch.is_whitespace() && *ch != '<' && *ch != '>')
    {
        at + 1
    } else {
        return None;
    };
    input
        .get(punct_end)
        .copied()
        .is_some_and(is_word_char)
        .then_some(punct_end)
}

fn enclosed(input: &[char], at: usize, open: char, close: char) -> Option<usize> {
    if input.get(at) != Some(&open) || input.get(at + 1).is_none_or(|ch| ch.is_whitespace()) {
        return None;
    }
    let mut pos = uri_chunk(input, at + 1)?;
    loop {
        if input.get(pos) == Some(&close) {
            return Some(pos + 1);
        }
        pos = uri_chunk(input, pos)?;
    }
}

/// The end of the words, joined by periods, that come before an `@`.
fn email_words(input: &[char], start: usize) -> Option<usize> {
    let mut at = email_word(input, start)?;
    while input.get(at) == Some(&'.') {
        match email_word(input, at + 1) {
            Some(end) => at = end,
            None => break,
        }
    }
    Some(at)
}

fn scan_email(input: &[char], start: usize) -> Option<BareLink> {
    let at = email_words(input, start)?;
    if input.get(at) != Some(&'@') {
        return None;
    }
    let mut end = subdomain(input, at + 1)?;
    while input.get(end) == Some(&'.') {
        match subdomain(input, end + 1) {
            Some(next) => end = next,
            None => break,
        }
    }
    let raw: String = input[start..end].iter().collect();
    let text = from_entities(&raw);
    let url = escape_uri(&format!("mailto:{text}"));
    Some(BareLink { end, text, url })
}

fn email_word(input: &[char], at: usize) -> Option<usize> {
    if !input.get(at).is_some_and(|ch| ch.is_alphanumeric()) {
        return None;
    }
    let mut end = at + 1;
    while input
        .get(end)
        .is_some_and(|ch| ch.is_alphanumeric() || "!\"#$%&'*+-/=?^_{|}~;".contains(*ch))
    {
        end += 1;
    }
    Some(end)
}

fn subdomain(input: &[char], at: usize) -> Option<usize> {
    let mut end = at;
    loop {
        match input.get(end) {
            Some(ch) if ch.is_alphanumeric() => end += 1,
            Some('-') if input.get(end + 1).is_none_or(|next| next.is_alphanumeric()) => {
                end += 1;
            }
            _ => break,
        }
    }
    (end > at).then_some(end)
}

/// Network.URI `escapeURIString` with Pandoc's unsafe-character predicate.
pub(super) fn escape_uri(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_whitespace() || "<>|\"{}[]^`".contains(ch) {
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

/// URI schemes accepted by Pandoc 3.14 for bare links (IANA list plus
/// `doi`, `isbn`, `javascript` and `pmid`).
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
    "isbn",
    "javascript",
    "pmid",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn link(text: &str) -> Option<(String, String, usize)> {
        let chars: Vec<char> = text.chars().collect();
        scan(&chars, 0, 0, &mut AddressFree::default()).map(|link| (link.text, link.url, link.end))
    }

    #[test]
    fn uris_stop_before_trailing_punctuation_and_escape_targets() {
        assert_eq!(
            link("http://example.com/path. next"),
            Some((
                "http://example.com/path".into(),
                "http://example.com/path".into(),
                23
            ))
        );
        assert_eq!(
            link("HTTP://X.COM/{a}"),
            Some(("HTTP://X.COM/{a}".into(), "HTTP://X.COM/%7Ba%7D".into(), 16))
        );
        assert_eq!(link("news: today"), None);
        assert_eq!(link("http:*x"), None);
    }

    #[test]
    fn emails_get_mailto_targets_and_drop_trailing_dots() {
        assert_eq!(
            link("a@b.c.d."),
            Some(("a@b.c.d".into(), "mailto:a@b.c.d".into(), 7))
        );
        assert_eq!(link("a.@b.com"), None);
    }
}
