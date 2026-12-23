//! Bare URI recognition shared by Creole autolinks and `~` escaped URIs.
//!
//! Mirrors the reference reader's URI rule: a registered scheme
//! (case-insensitive) and `:`, then word chunks, balanced `()`/`{}`/`[]`
//! chunks, and punctuation that is followed by a word character. The visible
//! label keeps the source spelling; only the link target is percent-escaped.

/// URI schemes the reference 3.14 reader recognises, verified one by one
/// against the pinned executable (`<scheme>:x` must become a link). Sorted for
/// binary search.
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

/// Whether `scheme` (without its `:`) is a URI scheme the reference knows.
pub(crate) fn is_registered_scheme(scheme: &str) -> bool {
    SCHEMES
        .binary_search(&scheme.to_ascii_lowercase().as_str())
        .is_ok()
}

/// A bare URI found in the source.
pub(super) struct BareUri {
    /// Source spelling, used as the visible label or escaped literal text.
    pub(super) original: String,
    /// Link target with spaces and `<>|"{}[]^`` ` percent-escaped.
    pub(super) target: String,
    /// Position just after the URI.
    pub(super) end: usize,
}

/// Parse a bare URI starting exactly at `start`.
pub(super) fn parse(text: &[char], start: usize) -> Option<BareUri> {
    let scheme_end = scheme_end(text, start)?;
    let mut at = scheme_end + 1;
    if matches!(text.get(at), Some('*' | '_' | ']')) {
        return None;
    }
    let body_start = at;
    while let Some(next) = chunk(text, at) {
        at = next;
    }
    if at == body_start {
        return None;
    }
    if text.get(at) == Some(&'/') {
        at += 1;
    }
    let original: String = text[start..at].iter().collect();
    let target = escape(&original);
    Some(BareUri {
        original,
        target,
        end: at,
    })
}

/// Position of the `:` that ends a registered scheme starting at `start`.
fn scheme_end(text: &[char], start: usize) -> Option<usize> {
    let mut lowered = String::new();
    let mut at = start;
    while let Some(&c) = text.get(at) {
        let folded = match c {
            'A'..='Z' => c.to_ascii_lowercase(),
            // Simple lowercase mappings onto ASCII used by case-insensitive matching.
            '\u{212A}' => 'k',
            '\u{0130}' => 'i',
            'a'..='z' | '0'..='9' | '.' | '+' | '-' => c,
            _ => break,
        };
        lowered.push(folded);
        at += 1;
    }
    (text.get(at) == Some(&':') && SCHEMES.binary_search(&lowered.as_str()).is_ok()).then_some(at)
}

/// One URI chunk: a balanced bracketed chunk or a plain chunk.
fn chunk(text: &[char], at: usize) -> Option<usize> {
    for (open, close) in [('(', ')'), ('{', '}'), ('[', ']')] {
        if text.get(at) == Some(&open)
            && let Some(inner) = plain_chunk(text, at + 1)
            && text.get(inner) == Some(&close)
        {
            return Some(inner + 1);
        }
    }
    plain_chunk(text, at)
}

/// Word characters, or punctuation that is immediately followed by a word
/// character (so trailing sentence punctuation stays outside the URI).
fn plain_chunk(text: &[char], at: usize) -> Option<usize> {
    let &first = text.get(at)?;
    if is_word_char(first) {
        let mut end = at + 1;
        while text.get(end).is_some_and(|&c| is_word_char(c)) {
            end += 1;
        }
        return Some(end);
    }
    let end = if first == ',' {
        let mut end = at + 1;
        while text.get(end) == Some(&',') {
            end += 1;
        }
        end
    } else if !is_haskell_space(first) && first != '<' && first != '>' {
        at + 1
    } else {
        return None;
    };
    text.get(end)
        .is_some_and(|&c| is_word_char(c))
        .then_some(end)
}

fn is_word_char(c: char) -> bool {
    matches!(
        c,
        '#' | '$' | '%' | '+' | '/' | '@' | '\\' | '_' | '-' | '&' | '='
    ) || c.is_alphanumeric()
}

/// Unicode space separators plus ASCII control whitespace and no-break space.
pub(super) fn is_haskell_space(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t'..='\r' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

fn escape(uri: &str) -> String {
    let mut escaped = String::with_capacity(uri.len());
    for c in uri.chars() {
        if is_haskell_space(c) || "<>|\"{}[]^`".contains(c) {
            let mut buffer = [0; 4];
            for byte in c.encode_utf8(&mut buffer).bytes() {
                escaped.push_str(&format!("%{byte:02X}"));
            }
        } else {
            escaped.push(c);
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(source: &str) -> Option<(String, String)> {
        let text: Vec<char> = source.chars().collect();
        parse(&text, 0).map(|found| (found.original, found.target))
    }

    #[test]
    fn schemes_are_sorted_for_binary_search() {
        assert!(SCHEMES.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn keeps_balanced_brackets_and_drops_trailing_punctuation() {
        assert_eq!(
            uri("http://ex.com/a_(b)?x=1. ok"),
            Some((
                "http://ex.com/a_(b)?x=1".to_owned(),
                "http://ex.com/a_(b)?x=1".to_owned()
            ))
        );
        assert_eq!(
            uri("HTTP://a.com/{x}[y]|^z"),
            Some((
                "HTTP://a.com/{x}[y]".to_owned(),
                "HTTP://a.com/%7Bx%7D%5By%5D".to_owned()
            ))
        );
    }

    #[test]
    fn rejects_unknown_schemes_and_markup_after_the_colon() {
        assert_eq!(uri("note:x"), None);
        assert_eq!(uri("http:*x"), None);
        assert_eq!(uri("http: x"), None);
    }
}
