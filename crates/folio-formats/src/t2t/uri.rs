//! Bare URL and e-mail recognition of Pandoc 3.14's txt2tags reader.
//!
//! The URL grammar is the reader's transcription of txt2tags 2.6's own
//! definition (protocol or `www`/`ftp` guess, optional login, domain, form
//! and anchor); e-mail addresses use Pandoc's shared `emailAddress`. Both are
//! wrapped in `try` by the reader, so they are pure look-ups here: `None`
//! leaves the position untouched.

/// A recognized address ending at `end`: the link target and link text.
pub(super) struct Autolink {
    pub end: usize,
    pub target: String,
    pub text: String,
}

const PROTOCOLS: &[&str] = &["http", "https", "ftp", "telnet", "gopher", "wais"];

/// Haskell's `isAlphaNum`, approximated by Rust's Unicode alphanumerics.
pub(super) fn is_alpha_num(ch: char) -> bool {
    ch.is_alphanumeric()
}

fn is_url_char(ch: char) -> bool {
    is_alpha_num(ch) || "%._/~:,=$@&+-".contains(ch)
}

/// Longest string of `options` that `input[at..]` starts with
/// (`oneOfStrings`).
pub(super) fn longest_prefix<'a>(
    input: &[char],
    at: usize,
    options: &[&'a str],
) -> Option<&'a str> {
    options
        .iter()
        .copied()
        .filter(|option| starts_with(input, at, option))
        .max_by_key(|option| option.chars().count())
}

pub(super) fn starts_with(input: &[char], at: usize, text: &str) -> bool {
    for (index, ch) in (at..).zip(text.chars()) {
        if input.get(index) != Some(&ch) {
            return false;
        }
    }
    true
}

fn take_while(input: &[char], mut at: usize, accept: impl Fn(char) -> bool) -> usize {
    while input.get(at).is_some_and(|ch| accept(*ch)) {
        at += 1;
    }
    at
}

/// `try ((<>) <$> proto <*> urlLogin)`.
fn protocol_and_login(input: &[char], at: usize) -> Option<usize> {
    let protocol = longest_prefix(input, at, PROTOCOLS)?;
    let mut pos = at + protocol.len();
    if !starts_with(input, pos, "://") {
        return None;
    }
    pos += 3;
    // urlLogin = option "" (try (many1 login, option (':' pass), '@'))
    let login_end = take_while(input, pos, |ch| is_alpha_num(ch) || "_.-".contains(ch));
    if login_end > pos {
        let mut end = login_end;
        if input.get(end) == Some(&':') {
            end = take_while(input, end + 1, |ch| ch != ' ' && ch != '@');
        }
        if input.get(end) == Some(&'@') {
            return Some(end + 1);
        }
    }
    Some(pos)
}

/// `guess`: `www`, `www2` or `www3` (any case) or `ftp`, then `.`.
fn guess(input: &[char], at: usize) -> Option<usize> {
    let matches_any_case = |pos: usize, word: &str| {
        word.chars().enumerate().all(|(offset, expected)| {
            input
                .get(pos + offset)
                .is_some_and(|ch| ch.to_ascii_lowercase() == expected)
        })
    };
    let mut pos = if matches_any_case(at, "www") {
        let mut pos = at + 3;
        if input.get(pos).is_some_and(|ch| matches!(ch, '2' | '3')) {
            pos += 1;
        }
        pos
    } else if matches_any_case(at, "ftp") {
        at + 3
    } else {
        return None;
    };
    if input.get(pos) != Some(&'.') {
        return None;
    }
    pos += 1;
    Some(pos)
}

/// The reader's `t2tURI`.
fn t2t_uri(input: &[char], at: usize) -> Option<usize> {
    let mut pos = protocol_and_login(input, at).or_else(|| guess(input, at))?;
    let domain_end = take_while(input, pos, is_url_char);
    if domain_end == pos {
        return None;
    }
    pos = take_while(input, domain_end, |ch| ch == '/');
    if input.get(pos) == Some(&'?') {
        let form_end = take_while(input, pos + 1, |ch| {
            is_url_char(ch) || ch == ';' || ch == '*'
        });
        if form_end == pos + 1 {
            return None;
        }
        pos = form_end;
    }
    if input.get(pos) == Some(&'#') {
        pos = take_while(input, pos + 1, |ch| is_alpha_num(ch) || "%._0".contains(ch));
    }
    Some(pos)
}

/// Pandoc's `escapeURI`: percent-encode white space and `<>|"{}[]^``.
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

/// Pandoc's shared `emailAddress`.
fn email_address(input: &[char], at: usize) -> Option<Autolink> {
    let is_email_char = |ch: char| is_alpha_num(ch) || "!\"#$%&'*+-/=?^_{|}~;".contains(ch);
    let word = |pos: usize| -> Option<usize> {
        if !input.get(pos).is_some_and(|ch| is_alpha_num(*ch)) {
            return None;
        }
        Some(take_while(input, pos + 1, is_email_char))
    };
    // subdomain = many1 (alphaNum <|> '-' not followed by a non-alphanumeric)
    let subdomain = |mut pos: usize| -> Option<usize> {
        let start = pos;
        loop {
            match input.get(pos) {
                Some(ch) if is_alpha_num(*ch) => pos += 1,
                Some('-') if input.get(pos + 1).is_none_or(|ch| is_alpha_num(*ch)) => {
                    pos += 1;
                }
                _ => break,
            }
        }
        (pos > start).then_some(pos)
    };
    // sepBy1' item (char '.')
    let dotted = |pos: usize, item: &dyn Fn(usize) -> Option<usize>| -> Option<usize> {
        let mut end = item(pos)?;
        while input.get(end) == Some(&'.') {
            match item(end + 1) {
                Some(next) => end = next,
                None => break,
            }
        }
        Some(end)
    };
    let mailbox_end = dotted(at, &word)?;
    if input.get(mailbox_end) != Some(&'@') {
        return None;
    }
    let domain_end = dotted(mailbox_end + 1, &subdomain)?;
    let raw: String = input[at..domain_end].iter().collect();
    let mut full = crate::twiki::entities::from_entities(&raw);
    let mut end = domain_end;
    if input.get(end) == Some(&'?') {
        // The `?` is not backtracked: a malformed query rejects the address.
        end = email_query(input, end + 1)?;
        full.extend(&input[domain_end..end]);
    }
    Some(Autolink {
        end,
        text: escape_uri(&format!("mailto:{full}")),
        target: full,
    })
}

/// The query after `address?` (observed grammar of the reference): an
/// alphanumeric key, `=`, and a value of alphanumerics, `&` (which must be
/// followed by an alphanumeric, else the address is rejected) and inner
/// punctuation (kept only when an alphanumeric follows).
fn email_query(input: &[char], at: usize) -> Option<usize> {
    let key_end = take_while(input, at, is_alpha_num);
    if key_end == at || input.get(key_end) != Some(&'=') {
        return None;
    }
    let value_start = key_end + 1;
    let mut pos = value_start;
    let alpha_num_at = |index: usize| input.get(index).is_some_and(|ch| is_alpha_num(*ch));
    loop {
        match input.get(pos) {
            Some(ch) if is_alpha_num(*ch) => pos += 1,
            Some('&') if alpha_num_at(pos + 1) => pos += 2,
            Some('&') => return None,
            Some(ch) if ".-=;/_*+@,:~$%".contains(*ch) && alpha_num_at(pos + 1) => pos += 1,
            _ => break,
        }
    }
    (pos > value_start).then_some(pos)
}

/// `try uri <|> emailAddress`, as used by the reader's `url` inline.
/// `has_at_sign` is whether there is an `@` before the next white space.
pub(super) fn autolink(input: &[char], at: usize, has_at_sign: bool) -> Option<Autolink> {
    if let Some(end) = t2t_uri(input, at) {
        let address: String = input[at..end].iter().collect();
        return Some(Autolink {
            end,
            text: escape_uri(&address),
            target: address,
        });
    }
    has_at_sign.then(|| email_address(input, at)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(text: &str) -> Option<(usize, String, String)> {
        let input: Vec<char> = text.chars().collect();
        autolink(&input, 0, true).map(|found| (found.end, found.target, found.text))
    }

    #[test]
    fn urls_follow_the_txt2tags_definition() {
        assert_eq!(
            link("http://example.com/a?q=1#frag, x").unwrap().1,
            "http://example.com/a?q=1#frag"
        );
        assert_eq!(link("https://user:pw@host.test/x y").unwrap().0, 27);
        assert_eq!(link("WWW2.example.org").unwrap().1, "WWW2.example.org");
        assert!(link("http://x.test? q").is_none());
        assert!(link("wx.example").is_none());
        assert!(link("www.").is_none());
    }

    #[test]
    fn email_addresses_are_reversed_and_escaped() {
        let (end, target, text) = link("a{b@x.test-.").unwrap();
        assert_eq!((end, target.as_str()), (10, "a{b@x.test"));
        assert_eq!(text, "mailto:a%7Bb@x.test");
        assert_eq!(link("a&amp;b@x.test").unwrap().1, "a&b@x.test");
        assert!(link("a..b@c.d").is_none());
        assert_eq!(link("a@b.c?x=1&y=a. z").unwrap().1, "a@b.c?x=1&y=a");
        assert_eq!(link("a@b.c?x=a&amp;b").unwrap().1, "a@b.c?x=a&amp;b");
        for rejected in ["a@b.c? ", "a@b.c?x ", "a@b.c?x=1& ", "a@b.c?x=a&&b"] {
            assert!(link(rejected).is_none(), "{rejected}");
        }
    }
}
