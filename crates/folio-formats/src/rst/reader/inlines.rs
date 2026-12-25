//! Inline grammar: Pandoc's `inline`/`inlineContent` alternatives, in the
//! reference order, plus the pandoc-types `Inlines` monoid.
use super::{Parser, is_space, to_key};
use folio_core::model::{Attr, Inline, MathType, QuoteType, Target};

/// Characters that end a `str` run.
const SPECIAL: &str = "\\`|*_<>$:/[]{}()-.\"'\u{2018}\u{2019}\u{201c}\u{201d}";
/// Special characters after which inline markup may still start.
const OPENERS: &str = "\"'(/<[{:\u{2018}\u{2019}\u{201c}\u{201d}";

/// pandoc-types' `Inlines` builder: neighbours meld only at the junction.
#[derive(Debug, Default)]
pub(in crate::rst) struct Builder(pub(in crate::rst) Vec<Inline>);

impl Builder {
    pub(in crate::rst) fn push(&mut self, inline: Inline) {
        let Some(last) = self.0.pop() else {
            self.0.push(inline);
            return;
        };
        let melded = match (last, inline) {
            (Inline::Space, Inline::Space) => Inline::Space,
            (Inline::Space, Inline::SoftBreak)
            | (Inline::SoftBreak, Inline::Space)
            | (Inline::SoftBreak, Inline::SoftBreak) => Inline::SoftBreak,
            (Inline::Space | Inline::SoftBreak, Inline::LineBreak)
            | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => Inline::LineBreak,
            (Inline::Str(mut a), Inline::Str(b)) => {
                a.push_str(&b);
                Inline::Str(a)
            }
            (Inline::Emph(mut a), Inline::Emph(b)) => {
                a.extend(b);
                Inline::Emph(a)
            }
            (Inline::Underline(mut a), Inline::Underline(b)) => {
                a.extend(b);
                Inline::Underline(a)
            }
            (Inline::Strong(mut a), Inline::Strong(b)) => {
                a.extend(b);
                Inline::Strong(a)
            }
            (Inline::Subscript(mut a), Inline::Subscript(b)) => {
                a.extend(b);
                Inline::Subscript(a)
            }
            (Inline::Superscript(mut a), Inline::Superscript(b)) => {
                a.extend(b);
                Inline::Superscript(a)
            }
            (Inline::Strikeout(mut a), Inline::Strikeout(b)) => {
                a.extend(b);
                Inline::Strikeout(a)
            }
            (last, inline) => {
                self.0.push(last);
                inline
            }
        };
        self.0.push(melded);
    }

    pub(in crate::rst) fn extend(&mut self, other: Vec<Inline>) {
        let mut other = other.into_iter();
        if let Some(first) = other.next() {
            self.push(first);
            self.0.extend(other);
        }
    }

    pub(in crate::rst) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `trimInlines`.
    pub(in crate::rst) fn trimmed(self) -> Vec<Inline> {
        trim(self.0)
    }
}

fn is_break(inline: &Inline) -> bool {
    matches!(
        inline,
        Inline::Space | Inline::SoftBreak | Inline::LineBreak
    )
}

pub(in crate::rst) fn trim(mut inlines: Vec<Inline>) -> Vec<Inline> {
    while inlines.last().is_some_and(is_break) {
        inlines.pop();
    }
    let start = inlines
        .iter()
        .position(|inline| !is_break(inline))
        .unwrap_or(inlines.len());
    inlines.drain(..start);
    inlines
}

/// pandoc-types' `text`: words, spaces and soft breaks.
pub(in crate::rst) fn text(source: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if matches!(ch, ' ' | '\t' | '\n' | '\r') {
            if !word.is_empty() {
                out.push(Inline::Str(std::mem::take(&mut word)));
            }
            let mut newline = ch == '\n';
            while let Some(&next) = chars.peek() {
                if !matches!(next, ' ' | '\t' | '\n' | '\r') {
                    break;
                }
                newline |= next == '\n';
                chars.next();
            }
            out.push(if newline {
                Inline::SoftBreak
            } else {
                Inline::Space
            });
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        out.push(Inline::Str(word));
    }
    out
}

pub(in crate::rst) fn link(label: Vec<Inline>, url: String) -> Inline {
    Inline::Link(
        Attr::empty(),
        label,
        Target {
            url,
            title: String::new(),
        },
    )
}

/// Pandoc's `escapeURI`.
pub(crate) fn escape_uri(text: &str) -> String {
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

/// Schemes Pandoc accepts for bare and embedded URIs.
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
    "ms-help",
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
    "opaquelocktoken",
    "openpgp4fpr",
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

/// More than any scheme has.
const LONGEST_SCHEME: usize = 64;

fn known_scheme(scheme: &str) -> bool {
    SCHEMES.contains(&scheme.to_ascii_lowercase().as_str())
}

/// Pandoc's `isURI`: an absolute URI with a known scheme.
pub(crate) fn is_uri(text: &str) -> bool {
    let escaped = escape_uri(text);
    let Some((scheme, rest)) = escaped.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|ch| ch.is_ascii_alphabetic())
        && chars.all(|ch| ch.is_ascii_alphanumeric() || "+-.".contains(ch))
        && known_scheme(scheme)
        && rest.chars().all(|ch| {
            ch.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(ch) || !ch.is_ascii()
        })
}

fn is_uri_word_char(ch: char) -> bool {
    "#$%+/@\\_-&=".contains(ch) || ch.is_alphanumeric()
}

fn is_email_char(ch: char) -> bool {
    ch.is_alphanumeric() || "!\"#$%&'*+-/=?^_{|}~;".contains(ch)
}

impl Parser<'_, '_> {
    /// Pandoc's `atStart`: markup cannot start right after a `str`.
    fn at_start(&self) -> bool {
        self.last_str_end != Some(self.pos)
    }

    /// Pandoc's `inline`.
    pub(in crate::rst) fn inline(&mut self) -> Option<Vec<Inline>> {
        if self.at_eof() {
            return None;
        }
        if let Some(note) = self.note() {
            return Some(vec![note]);
        }
        if self.at_start()
            && let Some(link) = self.link()
        {
            return Some(vec![link]);
        }
        self.inline_content()
    }

    /// Pandoc's `inlineContent`.
    fn inline_content(&mut self) -> Option<Vec<Inline>> {
        let ch = self.peek()?;
        let start = self.pos;
        let content = if self.st.steps == 0 {
            self.pos += 1;
            Some(vec![Inline::Str(ch.to_string())])
        } else {
            self.object(ch)
        };
        let looked_at = self.pos.saturating_sub(start) + 1;
        self.st.steps = self.st.steps.saturating_sub(looked_at);
        content
    }

    fn object(&mut self, ch: char) -> Option<Vec<Inline>> {
        match ch {
            ' ' | '\t' => {
                self.skip_spaces();
                return Some(vec![Inline::Space]);
            }
            '\n' => return self.endline().map(|inline| vec![inline]),
            _ => {}
        }
        if !SPECIAL.contains(ch) {
            return Some(vec![self.str_run()]);
        }
        if ch == '*' {
            if let Some(strong) = self.enclosed_markup("**", Inline::Strong) {
                return Some(vec![strong]);
            }
            if self.peek_at(1) != Some('*')
                && let Some(emph) = self.enclosed_markup("*", Inline::Emph)
            {
                return Some(vec![emph]);
            }
        }
        if ch == '`'
            && let Some(code) = self.code()
        {
            let mut rendered = vec![code];
            if let Some(suffix) = self.interpreted_suffix() {
                rendered.push(suffix);
            }
            return Some(rendered);
        }
        if ch == '|'
            && let Some(subst) = self.subst()
        {
            return Some(vec![subst]);
        }
        if matches!(ch, ':' | '`')
            && let Some(role) = self.interpreted_role()
        {
            return Some(role);
        }
        if self.st.smart
            && let Some(inlines) = self.smart(ch, Self::inline)
        {
            return Some(inlines);
        }
        if ch == '-' {
            return Some(vec![self.hyphens()]);
        }
        if ch == '\\' && self.pos + 1 < self.c.len() {
            return Some(self.escaped_char());
        }
        self.pos += 1;
        if !OPENERS.contains(ch) {
            self.last_str_end = Some(self.pos);
        }
        Some(vec![Inline::Str(ch.to_string())])
    }

    fn str_run(&mut self) -> Inline {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if matches!(ch, ' ' | '\t' | '\n') || SPECIAL.contains(ch) {
                break;
            }
            self.pos += 1;
        }
        self.last_str_end = Some(self.pos);
        Inline::Str(self.c[start..self.pos].iter().collect())
    }

    /// Pandoc's `endline`.
    fn endline(&mut self) -> Option<Inline> {
        if self.peek() != Some('\n') || self.blank_line_at(self.pos + 1) {
            return None;
        }
        if self.list_item {
            let save = self.pos;
            self.pos += 1;
            let marker = self.ordered_marker_followed_by_space() || self.bullet_start().is_some();
            self.pos = save;
            if marker {
                return None;
            }
        }
        self.pos += 1;
        Some(Inline::SoftBreak)
    }

    fn ordered_marker_followed_by_space(&mut self) -> bool {
        let save = self.pos;
        let found = self.any_ordered_marker().is_some() && matches!(self.peek(), Some(' ' | '\t'));
        self.pos = save;
        found
    }

    /// Quotes, apostrophes, dashes and ellipses. `read` reads the text between
    /// quotes.
    fn smart(
        &mut self,
        ch: char,
        read: fn(&mut Self) -> Option<Vec<Inline>>,
    ) -> Option<Vec<Inline>> {
        let (text, length) = match ch {
            '\'' | '"' => return Some(self.quoted(ch, read)),
            '\u{2019}' => ("\u{2019}", 1),
            '-' if self.starts_with("---") => ("\u{2014}", 3),
            '-' if self.starts_with("--") => ("\u{2013}", 2),
            '.' if self.starts_with("...") => ("\u{2026}", 3),
            _ => return None,
        };
        self.pos += length;
        Some(vec![Inline::Str(text.to_owned())])
    }

    /// A quotation, or the mark alone where none starts or it does not end.
    fn quoted(&mut self, mark: char, read: fn(&mut Self) -> Option<Vec<Inline>>) -> Vec<Inline> {
        let start = self.pos;
        let is_double = mark == '"';
        let opens = self.at_start()
            && self.quotation != Some(mark)
            && self.st.quotations < super::MAX_DEPTH
            && self.peek_at(1).is_some_and(|next| !is_space(next));
        self.pos += 1;
        if opens {
            let saved = self.last_str_end;
            let outer = self.quotation.replace(mark);
            self.st.quotations += 1;
            let mut content = Builder::default();
            let closed = loop {
                let ends_word =
                    is_double || !self.peek_at(1).is_some_and(|next| next.is_alphanumeric());
                if self.peek() == Some(mark) && ends_word {
                    break is_double || !content.is_empty();
                }
                match read(self) {
                    Some(inlines) => content.extend(inlines),
                    None => break false,
                }
            };
            self.st.quotations -= 1;
            self.quotation = outer;
            if closed {
                self.pos += 1;
                let kind = if is_double {
                    QuoteType::DoubleQuote
                } else {
                    QuoteType::SingleQuote
                };
                return vec![Inline::Quoted(kind, content.0)];
            }
            self.pos = start + 1;
            self.last_str_end = saved;
        }
        let text = match (is_double, opens) {
            (true, true) => "\u{201c}",
            (true, false) => "\u{201d}",
            (false, _) => "\u{2019}",
        };
        vec![Inline::Str(text.to_owned())]
    }

    fn hyphens(&mut self) -> Inline {
        let start = self.pos;
        while self.peek() == Some('-') {
            self.pos += 1;
        }
        Inline::Str(self.c[start..self.pos].iter().collect())
    }

    fn escaped_char(&mut self) -> Vec<Inline> {
        let ch = self.c[self.pos + 1];
        self.pos += 2;
        if matches!(ch, ' ' | '\n' | '\r') {
            Vec::new()
        } else {
            if !OPENERS.contains(ch) {
                self.last_str_end = Some(self.pos);
            }
            vec![Inline::Str(ch.to_string())]
        }
    }

    /// Emphasis and strong emphasis contents: text, spaces, breaks, escapes.
    fn plain_content(&mut self) -> Option<Vec<Inline>> {
        let ch = self.peek()?;
        match ch {
            ' ' | '\t' => {
                self.skip_spaces();
                Some(vec![Inline::Space])
            }
            '\n' => self.endline().map(|inline| vec![inline]),
            _ if self.st.smart
                && let Some(inlines) = self.smart(ch, Self::plain_content) =>
            {
                Some(inlines)
            }
            '-' => Some(vec![self.hyphens()]),
            '\\' if self.pos + 1 < self.c.len() => Some(self.escaped_char()),
            _ if !SPECIAL.contains(ch) => Some(vec![self.str_run()]),
            _ => {
                self.pos += 1;
                if !OPENERS.contains(ch) {
                    self.last_str_end = Some(self.pos);
                }
                Some(vec![Inline::Str(ch.to_string())])
            }
        }
    }

    /// `enclosed (atStart delim) delim content` for `*` and `**`.
    fn enclosed_markup(&mut self, delim: &str, build: fn(Vec<Inline>) -> Inline) -> Option<Inline> {
        if !self.at_start() || !self.starts_with(delim) {
            return None;
        }
        let start = self.pos;
        let save_last = self.last_str_end;
        self.pos += delim.len();
        if self.peek().is_none_or(is_space) {
            self.pos = start;
            return None;
        }
        let mut out = Builder::default();
        let mut first = true;
        loop {
            if !first && self.eat_str(delim) {
                return Some(build(out.trimmed()));
            }
            first = false;
            match self.plain_content() {
                Some(piece) => out.extend(piece),
                None => {
                    self.pos = start;
                    self.last_str_end = save_last;
                    return None;
                }
            }
        }
    }

    /// Inline literal: ``` ``text`` ```.
    fn code(&mut self) -> Option<Inline> {
        if !self.starts_with("``") {
            return None;
        }
        let start = self.pos + 2;
        let mut index = start;
        while index + 1 < self.c.len() {
            if self.c[index] == '`' && self.c[index + 1] == '`' {
                let raw: String = self.c[start..index].iter().collect();
                self.pos = index + 2;
                let joined = raw.split('\n').collect::<Vec<_>>().join(" ");
                let joined = if raw.ends_with('\n') {
                    joined.trim_end_matches(' ').to_owned()
                } else {
                    joined
                };
                return Some(Inline::Code(
                    Attr::empty(),
                    joined.trim_matches(is_space).to_owned(),
                ));
            }
            index += 1;
        }
        None
    }

    /// Substitution reference `|name|`, optionally a reference `|name|_`.
    fn subst(&mut self) -> Option<Inline> {
        let start = self.pos;
        let save_last = self.last_str_end;
        self.pos += 1;
        let ok = self.peek().is_some_and(|ch| !is_space(ch))
            && self.nested(|parser| {
                let mut first = true;
                loop {
                    if !first && parser.eat('|') {
                        return true;
                    }
                    first = false;
                    if parser.inline().is_none() {
                        return false;
                    }
                }
            });
        if !ok {
            self.pos = start;
            self.last_str_end = save_last;
            return None;
        }
        self.last_str_end = save_last;
        let raw: String = self.c[start..self.pos].iter().collect();
        let placeholder = link(text(&raw), format!("##SUBST##{raw}"));
        if self.eat('_') {
            let anonymous = self.eat('_');
            let name: String = raw[1..raw.len() - 1].to_owned();
            let key = if anonymous { "_".to_owned() } else { name };
            return Some(link(vec![placeholder], format!("##REF##{key}")));
        }
        Some(placeholder)
    }

    /// Footnote reference `[1]_`, `[#]_`, `[#label]_`, `[*]_`.
    fn note(&mut self) -> Option<Inline> {
        let start = self.pos;
        self.skip_spaces();
        if let Some(label) = self.note_marker()
            && self.eat('_')
        {
            return Some(link(
                vec![Inline::Str(label.clone())],
                format!("##NOTE##{label}"),
            ));
        }
        self.pos = start;
        None
    }

    pub(in crate::rst) fn note_marker(&mut self) -> Option<String> {
        let start = self.pos;
        if !self.eat('[') {
            return None;
        }
        let digits_start = self.pos;
        while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
            self.pos += 1;
        }
        let label = if self.pos > digits_start {
            Some(self.c[digits_start..self.pos].iter().collect::<String>())
        } else if self.eat('#') {
            match self.simple_reference_name() {
                Some(name) => Some(format!("#{name}")),
                None => Some("#".to_owned()),
            }
        } else if self.eat('*') {
            Some("*".to_owned())
        } else {
            None
        };
        match label {
            Some(label) if self.eat(']') => Some(label),
            _ => {
                self.pos = start;
                None
            }
        }
    }

    /// Pandoc's `simpleReferenceName`.
    pub(in crate::rst) fn simple_reference_name(&mut self) -> Option<String> {
        let start = self.pos;
        if !self.peek().is_some_and(char::is_alphanumeric) {
            return None;
        }
        self.pos += 1;
        loop {
            match self.peek() {
                Some(ch) if ch.is_alphanumeric() => self.pos += 1,
                Some(ch)
                    if "-_:+.".contains(ch)
                        && self.peek_at(1).is_some_and(char::is_alphanumeric) =>
                {
                    self.pos += 2
                }
                _ => break,
            }
        }
        Some(self.c[start..self.pos].iter().collect())
    }

    /// Pandoc's `link`: embedded URIs, references, inline targets, autolinks.
    fn link(&mut self) -> Option<Inline> {
        let ch = self.peek()?;
        if ch == '`' {
            if let Some(link) = self.explicit_link() {
                return Some(link);
            }
        }
        if let Some(link) = self.reference_link() {
            return Some(link);
        }
        if ch == '_'
            && let Some(span) = self.inline_target()
        {
            return Some(span);
        }
        if ch.is_alphanumeric() {
            if let Some(link) = self.auto_uri() {
                return Some(link);
            }
            if let Some(link) = self.auto_email() {
                return Some(link);
            }
        }
        None
    }

    /// `` `label <target>`_ `` and the anonymous `__` form.
    fn explicit_link(&mut self) -> Option<Inline> {
        let start = self.pos;
        let save_last = self.last_str_end;
        let fail = |parser: &mut Self| {
            parser.pos = start;
            parser.last_str_end = save_last;
            None
        };
        self.pos += 1;
        if self.peek() == Some('`') {
            return fail(self);
        }
        let mut label = Builder::default();
        loop {
            if self.eat('<') {
                break;
            }
            if self.peek() == Some('`') {
                return fail(self);
            }
            let role_start = self.pos;
            let is_role = self.peek() == Some(':') && self.role_name().is_some();
            if is_role && self.peek() == Some('`') {
                return fail(self);
            }
            if is_role || self.peek() == Some('|') {
                self.pos += usize::from(!is_role);
                label.push(Inline::Str(self.c[role_start..self.pos].iter().collect()));
                continue;
            }
            match self.inline_content() {
                Some(piece) => label.extend(piece),
                None => return fail(self),
            }
        }
        let src_start = self.pos;
        while let Some(ch) = self.peek() {
            if ch == '>' || ch == '\n' {
                break;
            }
            self.pos += 1;
        }
        if !self.eat('>') {
            return fail(self);
        }
        let src: String = self.c[src_start..self.pos - 1].iter().collect();
        let src = src.trim_matches(is_space).to_owned();
        self.skip_spaces();
        if !self.eat_str("`_") {
            return fail(self);
        }
        self.eat('_');
        self.last_str_end = save_last;
        let label = label.trimmed();
        let label = if label.is_empty() {
            vec![Inline::Str(src.clone())]
        } else {
            label
        };
        if is_uri(&src) {
            let key = to_key(&super::stringify(&label));
            self.st.keys.entry(key).or_insert(super::Target {
                url: src.clone(),
                ..super::Target::default()
            });
            return Some(link(label, src));
        }
        if let Some(reference) = src.strip_suffix('_') {
            return Some(link(label, format!("##REF##{reference}")));
        }
        Some(link(label, src))
    }

    /// `name_`, `` `quoted name`_ ``, `name__`, `[CITATION]_`.
    fn reference_link(&mut self) -> Option<Inline> {
        let start = self.pos;
        let name = if self.peek() == Some('`') {
            self.pos += 1;
            if self.peek() == Some('`') {
                self.pos = start;
                return None;
            }
            let name_start = self.pos;
            while self.peek().is_some_and(|ch| ch != '`') {
                self.pos += 1;
            }
            if !self.eat('`') {
                self.pos = start;
                return None;
            }
            self.c[name_start..self.pos - 1].iter().collect::<String>()
        } else if self.peek() == Some('[') {
            self.pos += 1;
            match self.simple_reference_name() {
                Some(name) if self.eat(']') => format!("[{name}]"),
                _ => {
                    self.pos = start;
                    return None;
                }
            }
        } else if self.nameless.contains(&start) {
            return None;
        } else {
            self.simple_reference_name()?
        };
        if !self.eat('_') {
            // From wherever the name is entered, it has the same end.
            if self.c[start].is_alphanumeric() {
                self.nameless = start..self.pos;
            }
            self.pos = start;
            return None;
        }
        let anonymous = self.eat('_');
        if self.peek().is_some_and(char::is_alphanumeric) {
            self.pos = start;
            return None;
        }
        let key = if anonymous {
            "_".to_owned()
        } else {
            name.clone()
        };
        Some(link(text(&name), format!("##REF##{key}")))
    }

    /// Inline internal target `` _`name` ``.
    fn inline_target(&mut self) -> Option<Inline> {
        let start = self.pos;
        if !self.eat_str("_`") || self.peek() == Some('`') {
            self.pos = start;
            return None;
        }
        let name_start = self.pos;
        while self.peek().is_some_and(|ch| ch != '`') {
            self.pos += 1;
        }
        if !self.eat('`') {
            self.pos = start;
            return None;
        }
        let name: String = self.c[name_start..self.pos - 1].iter().collect();
        let label = text(&name);
        let options = crate::tiki::identifiers::IdentifierOptions {
            auto: true,
            ..self.st.identifier_options
        };
        let identifier =
            crate::tiki::identifiers::IdentifierRegistry::default().register(options, &label);
        self.st.keys.insert(
            to_key(&name),
            super::Target {
                url: format!("#{identifier}"),
                ..super::Target::default()
            },
        );
        Some(Inline::Span(
            Attr {
                identifier,
                ..Attr::empty()
            },
            label,
        ))
    }

    /// Pandoc's `uri` as a bare autolink.
    fn auto_uri(&mut self) -> Option<Inline> {
        let start = self.pos;
        let scheme_start = self.pos;
        while self.pos - start < LONGEST_SCHEME
            && self
                .peek()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || "+-.".contains(ch))
        {
            self.pos += 1;
        }
        let scheme: String = self.c[scheme_start..self.pos].iter().collect();
        if !known_scheme(&scheme) || !self.eat(':') {
            self.pos = start;
            return None;
        }
        let body_start = self.pos;
        loop {
            let before = self.pos;
            if !(self.uri_between('(', ')')
                || self.uri_between('{', '}')
                || self.uri_between('[', ']')
                || self.uri_chunk())
            {
                self.pos = before;
                break;
            }
        }
        if self.pos == body_start {
            self.pos = start;
            return None;
        }
        self.eat('/');
        let original: String = self.c[start..self.pos].iter().collect();
        Some(link(
            vec![Inline::Str(original.clone())],
            escape_uri(&original),
        ))
    }

    fn uri_chunk(&mut self) -> bool {
        let start = self.pos;
        while self.peek().is_some_and(is_uri_word_char) {
            self.pos += 1;
        }
        if self.pos > start {
            return true;
        }
        if self.peek() == Some('%') && self.peek_at(1).is_some_and(|ch| ch.is_ascii_hexdigit()) {
            self.pos += 1;
            while self.peek().is_some_and(|ch| ch.is_ascii_hexdigit()) {
                self.pos += 1;
            }
            return true;
        }
        // Punctuation is allowed only when a word character follows.
        let punct_start = self.pos;
        if self.peek() == Some(',') {
            while self.peek() == Some(',') {
                self.pos += 1;
            }
        } else if self
            .peek()
            .is_some_and(|ch| !is_space(ch) && ch != '<' && ch != '>')
        {
            self.pos += 1;
        } else {
            return false;
        }
        let next_ok = self.peek().is_some_and(is_uri_word_char)
            || (self.peek() == Some('%')
                && self.peek_at(1).is_some_and(|ch| ch.is_ascii_hexdigit()));
        if !next_ok {
            self.pos = punct_start;
            return false;
        }
        true
    }

    fn uri_between(&mut self, open: char, close: char) -> bool {
        let start = self.pos;
        if self.eat(open) && self.uri_chunk() && self.eat(close) {
            return true;
        }
        self.pos = start;
        false
    }

    /// Pandoc's `emailAddress` as a bare autolink.
    fn auto_email(&mut self) -> Option<Inline> {
        let start = self.pos;
        let email_word = |parser: &mut Self| -> bool {
            if !parser.peek().is_some_and(char::is_alphanumeric) {
                return false;
            }
            parser.pos += 1;
            while parser.peek().is_some_and(is_email_char) {
                parser.pos += 1;
            }
            true
        };
        let dotted = |parser: &mut Self, part: &dyn Fn(&mut Self) -> bool| -> bool {
            if !part(parser) {
                return false;
            }
            loop {
                let save = parser.pos;
                if parser.eat('.') && part(parser) {
                    continue;
                }
                parser.pos = save;
                return true;
            }
        };
        let subdomain = |parser: &mut Self| -> bool {
            let begin = parser.pos;
            loop {
                match parser.peek() {
                    Some(ch) if ch.is_alphanumeric() => parser.pos += 1,
                    Some('-') if parser.peek_at(1).is_some_and(char::is_alphanumeric) => {
                        parser.pos += 1
                    }
                    _ => break,
                }
            }
            parser.pos > begin
        };
        if !self.address_free.allows(0, start) {
            return None;
        }
        let has_words = dotted(self, &email_word);
        let words_end = self.pos;
        if !has_words || !self.eat('@') || !dotted(self, &subdomain) {
            self.address_free.exclude(0, start, words_end);
            self.pos = start;
            return None;
        }
        let address: String = self.c[start..self.pos].iter().collect();
        Some(link(
            vec![Inline::Str(address.clone())],
            escape_uri(&format!("mailto:{address}")),
        ))
    }

    /// `:role:`text``, `` `text`:role: `` and the default role.
    fn interpreted_role(&mut self) -> Option<Vec<Inline>> {
        let start = self.pos;
        let save_last = self.last_str_end;
        // From whichever colon the name of a role is entered, it has the same
        // end.
        if self.peek() == Some(':') && !self.roleless.contains(&start) {
            let role = self.role_name();
            let role_end = self.pos;
            if let Some(role) = role {
                if let Some(contents) = self.unmarked_interpreted_text() {
                    self.last_str_end = save_last;
                    return Some(self.role(&contents, &role));
                }
                self.roleless = start..role_end - 1;
            }
        }
        self.pos = start;
        if let Some(contents) = self.unmarked_interpreted_text() {
            let role = match self.role_name() {
                Some(role) => role,
                // What follows a colon has to be a role.
                None if self.peek() == Some(':') => {
                    self.pos = start;
                    self.last_str_end = save_last;
                    return None;
                }
                None => self.st.default_role.clone(),
            };
            self.last_str_end = save_last;
            let mut rendered = self.role(&contents, &role);
            if let Some(suffix) = self.interpreted_suffix() {
                rendered.push(suffix);
            }
            return Some(rendered);
        }
        self.pos = start;
        self.last_str_end = save_last;
        None
    }

    fn role(&self, contents: &str, name: &str) -> Vec<Inline> {
        let Some(role) = self.st.roles.get(name) else {
            return render_role(contents, name);
        };
        if role.base == "raw" {
            return vec![Inline::RawInline(role.format.clone(), contents.to_owned())];
        }
        let mut rendered = render_role(contents, &role.base);
        if matches!(role.base.as_str(), "code" | "literal" | "span") {
            for inline in &mut rendered {
                if let Inline::Code(attr, _) | Inline::Span(attr, _) = inline {
                    attr.classes.clone_from(&role.classes);
                }
            }
        }
        rendered
    }

    fn interpreted_suffix(&mut self) -> Option<Inline> {
        let start = self.pos;
        if !self.eat('_') {
            return None;
        }
        let suffix_start = self.pos;
        while self.peek().is_some_and(char::is_alphanumeric) {
            self.pos += 1;
        }
        if self.pos == suffix_start {
            self.pos = start;
            return None;
        }
        let suffix: String = self.c[suffix_start..self.pos].iter().collect();
        Some(Inline::Span(
            Attr {
                identifier: suffix.clone(),
                ..Attr::empty()
            },
            vec![Inline::Str(suffix)],
        ))
    }

    fn role_name(&mut self) -> Option<String> {
        let start = self.pos;
        if !self.eat(':') {
            return None;
        }
        let name_start = self.pos;
        // Single punctuation characters may stand before letters and digits.
        loop {
            let separator = usize::from(self.peek().is_some_and(|ch| "-_+:.".contains(ch)));
            if !self.peek_at(separator).is_some_and(char::is_alphanumeric) {
                break;
            }
            self.pos += separator + 1;
        }
        if self.pos == name_start || !self.eat(':') {
            self.roleless = start..self.pos;
            self.pos = start;
            return None;
        }
        Some(self.c[name_start..self.pos - 1].iter().collect())
    }

    fn unmarked_interpreted_text(&mut self) -> Option<String> {
        let start = self.pos;
        if !self.at_start() || !self.eat('`') {
            return None;
        }
        let mut contents = String::new();
        loop {
            match self.peek() {
                None => break,
                Some('\\') => match self.peek_at(1) {
                    Some(next) if next != '\n' => {
                        contents.push('\\');
                        contents.push(next);
                        self.pos += 2;
                    }
                    _ => break,
                },
                Some('\n') => {
                    if self.blank_line_at(self.pos + 1) {
                        break;
                    }
                    contents.push('\n');
                    self.pos += 1;
                }
                Some('`') => {
                    let save = self.pos;
                    self.pos += 1;
                    let marker = self.role_name().is_some();
                    self.pos = save;
                    if !marker && self.peek_at(1).is_some_and(char::is_alphanumeric) {
                        contents.push('`');
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                Some(ch) => {
                    contents.push(ch);
                    self.pos += 1;
                }
            }
        }
        self.st.steps = self.st.steps.saturating_sub(contents.len());
        if contents.is_empty() || !self.eat('`') {
            self.pos = start;
            return None;
        }
        Some(contents)
    }
}

/// Pandoc's `treatAsText`: backslashes removed, escaped spaces dropped.
fn treat_as_text(contents: &str) -> Vec<Inline> {
    let mut pieces = contents.split('\\');
    let mut out = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        out.push_str(piece.trim_start_matches(' '));
    }
    text(&out)
}

fn render_role(contents: &str, role: &str) -> Vec<Inline> {
    let inline = match role {
        "sup" | "superscript" => Inline::Superscript(treat_as_text(contents)),
        "sub" | "subscript" => Inline::Subscript(treat_as_text(contents)),
        "emphasis" => Inline::Emph(treat_as_text(contents)),
        "strong" => Inline::Strong(treat_as_text(contents)),
        "rfc-reference" | "RFC" => {
            let label = format!("RFC {contents}");
            Inline::Link(
                Attr::empty(),
                vec![Inline::Str(label.clone())],
                Target {
                    url: format!("http://www.faqs.org/rfcs/rfc{contents}.html"),
                    title: label,
                },
            )
        }
        "pep-reference" | "PEP" => {
            let label = format!("PEP {contents}");
            let padding = "0".repeat(4usize.saturating_sub(contents.chars().count()));
            Inline::Link(
                Attr::empty(),
                vec![Inline::Str(label.clone())],
                Target {
                    url: format!("http://www.python.org/dev/peps/pep-{padding}{contents}/"),
                    title: label,
                },
            )
        }
        "literal" | "code" => Inline::Code(Attr::empty(), contents.to_owned()),
        "math" => Inline::Math(MathType::InlineMath, contents.to_owned()),
        "title-reference" | "title" | "t" => Inline::Span(
            Attr {
                classes: vec!["title-ref".to_owned()],
                ..Attr::empty()
            },
            treat_as_text(contents),
        ),
        "span" => Inline::Span(Attr::empty(), treat_as_text(contents)),
        "mark" => Inline::Span(
            Attr {
                classes: vec!["mark".to_owned()],
                ..Attr::empty()
            },
            treat_as_text(contents),
        ),
        _ => Inline::Code(
            Attr {
                identifier: String::new(),
                classes: vec!["interpreted-text".to_owned()],
                key_values: vec![("role".to_owned(), role.to_owned())],
            },
            contents.to_owned(),
        ),
    };
    vec![inline]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_melds_only_at_the_junction() {
        let mut builder = Builder::default();
        builder.push(Inline::Emph(vec![Inline::Str("a".into())]));
        builder.extend(vec![
            Inline::Emph(vec![Inline::Str("b".into())]),
            Inline::Space,
        ]);
        builder.push(Inline::SoftBreak);
        assert_eq!(
            builder.0,
            vec![
                Inline::Emph(vec![Inline::Str("a".into()), Inline::Str("b".into())]),
                Inline::SoftBreak
            ]
        );
    }

    #[test]
    fn uri_escaping_and_detection() {
        assert_eq!(escape_uri("a b|c"), "a%20b%7Cc");
        assert!(is_uri("https://example.org/x"));
        assert!(!is_uri("relative/path.html"));
    }
}
