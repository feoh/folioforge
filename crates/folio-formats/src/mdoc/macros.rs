//! Inline mdoc macros on one control line.
//!
//! The spacing rules follow Pandoc 3.14's mdoc reader: opening delimiters
//! attach to what follows, closing delimiters to what precedes, `|` is
//! spaced on both sides, and most semantic macros re-apply to the arguments
//! that follow a delimiter. Enclosure macros (`Op`, `Dq`, `Pq`, ...) and
//! section headings move leading opening delimiters and trailing closing
//! delimiters of literal text outside the enclosure.
use super::ParseError;
use super::inlines::{Inlines, stringify};
use super::lex::Tok;
use super::markers::{self, Marker};
use folio_core::model::{Attr, Inline, QuoteType, Target};

/// Document-wide state the inline macros read.
#[derive(Debug, Default)]
pub(super) struct Context {
    /// The utility name from the first `Nm` of the NAME section.
    pub(super) name: Option<String>,
    /// `Sm off`: no spaces between macro arguments or joined lines.
    pub(super) spacing_off: bool,
}

/// One control line's inlines, plus the delimiter state that decides how
/// it joins neighbouring lines (`Oo` at the end of a line, `Oc` at the
/// start of the next).
#[derive(Debug, Default)]
pub(super) struct LineInlines {
    pub(super) inlines: Inlines,
    pub(super) open_end: bool,
    pub(super) close_start: bool,
    /// The line begins with `Ap`, which attaches to a preceding macro line
    /// but not to a preceding text line.
    pub(super) apostrophe_start: bool,
    /// The line ends with `Ns`, `Ap` or `Pf`, which glue it to a following
    /// macro line (but not to a following text line).
    pub(super) glue_end: bool,
    pub(super) text_line: bool,
}

#[derive(Debug, Default)]
struct Builder {
    out: Inlines,
    started: bool,
    nospace: bool,
    /// The line begins with the closing half of a multi-line enclosure.
    close_start: bool,
    /// The line ends with the opening half of a multi-line enclosure.
    open_end: bool,
    apostrophe_start: bool,
    glue: bool,
    fl_prefix: String,
    spacing_off: bool,
}

impl Builder {
    fn word(&mut self, item: Inlines) {
        if item.is_empty() {
            return;
        }
        if self.started && !self.nospace && !self.spacing_off {
            self.out.push(Inline::Space);
        }
        self.out.append(item);
        self.started = true;
        self.nospace = false;
        self.open_end = false;
        self.glue = false;
    }

    fn open(&mut self, text: &str) {
        self.word(Inlines::str(text));
        self.nospace = true;
    }

    fn close(&mut self, text: &str) {
        self.out.push(Inline::Str(text.to_owned()));
        self.started = true;
        self.nospace = false;
        self.open_end = false;
        self.glue = false;
    }

    fn open_part(&mut self, item: Inline) {
        self.word(Inlines::one(item));
        self.nospace = true;
        self.open_end = true;
    }

    fn close_part(&mut self, item: Inline) {
        if !self.started {
            self.close_start = true;
        }
        self.out.push(item);
        self.started = true;
        self.nospace = false;
        self.open_end = false;
    }

    fn middle(&mut self, text: &str) {
        self.word(Inlines::str(text));
    }

    /// `|` among literal words also leaves a space behind it.
    fn plain_middle(&mut self, text: &str) {
        self.word(Inlines::str(text));
        self.out.push(Inline::Space);
        self.nospace = true;
    }
}

fn code(class: &str, text: impl Into<String>) -> Inline {
    Inline::Code(
        Attr {
            identifier: String::new(),
            classes: vec![class.to_owned()],
            key_values: Vec::new(),
        },
        text.into(),
    )
}

fn span(class: &str, content: Vec<Inline>) -> Inline {
    Inline::Span(
        Attr {
            identifier: String::new(),
            classes: vec![class.to_owned()],
            key_values: Vec::new(),
        },
        content,
    )
}

fn words(lits: &[String]) -> Inlines {
    let mut out = Inlines::new();
    for (index, lit) in lits.iter().enumerate() {
        if index > 0 {
            out.push(Inline::Space);
        }
        out.push(Inline::Str(lit.clone()));
    }
    out
}

/// How a re-applying semantic macro renders its literal arguments.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    Code(&'static str),
    Flag,
    Emph,
    Strong,
    Span(&'static str),
}

fn style(name: &str) -> Option<Style> {
    Some(match name {
        "Ar" | "Fa" | "Ft" | "Va" | "Vt" => Style::Code("variable"),
        "Cd" => Style::Code("Cd"),
        "Cm" => Style::Code("Cm"),
        "Dv" => Style::Code("Dv"),
        "Er" => Style::Code("Er"),
        "Ev" => Style::Code("Ev"),
        "Ic" => Style::Code("Ic"),
        "Li" => Style::Code("Li"),
        "Fl" => Style::Flag,
        "Em" => Style::Emph,
        "Sy" => Style::Strong,
        "Ad" => Style::Span("Ad"),
        "An" => Style::Span("An"),
        "Ms" => Style::Span("Ms"),
        "Pa" => Style::Span("Pa"),
        "Sx" => Style::Span("Sx"),
        _ => return None,
    })
}

/// Enclosure macros on a single line and their opening/closing text.
fn enclosure(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "Aq" => ("\u{27e8}", "\u{27e9}"),
        "Bq" => ("[", "]"),
        "Brq" => ("{", "}"),
        "Op" => ("[", "]"),
        "Pq" => ("(", ")"),
        "Qq" => ("\"", "\""),
        _ => return None,
    })
}

/// Opening and closing halves of multi-part enclosures (`Oo` ... `Oc`).
fn part_enclosure(name: &str) -> Option<(bool, &'static str)> {
    Some(match name {
        "Ao" => (true, "\u{27e8}"),
        "Ac" => (false, "\u{27e9}"),
        "Bo" | "Oo" => (true, "["),
        "Bc" | "Oc" => (false, "]"),
        "Bro" => (true, "{"),
        "Brc" => (false, "}"),
        "Po" => (true, "("),
        "Pc" => (false, ")"),
        "Qo" => (true, "\""),
        "Qc" => (false, "\""),
        _ => return None,
    })
}

/// `At` version arguments: `v1`..`v7`, `32v`, `III`, `V` and `V.1`..`V.4`.
fn att_version(version: &str) -> Option<String> {
    match version {
        "32v" => Some("Version 7 AT&T UNIX/32V".to_owned()),
        "III" | "V" => Some(format!("AT&T System {version} UNIX")),
        _ => {
            if let Some(release) = version.strip_prefix("V.")
                && matches!(release, "1" | "2" | "3" | "4")
            {
                return Some(format!("AT&T System V Release {release} UNIX"));
            }
            let number = version.strip_prefix('v')?;
            matches!(number, "1" | "2" | "3" | "4" | "5" | "6" | "7")
                .then(|| format!("Version {number} AT&T UNIX"))
        }
    }
}

/// `St` standard names, as the reference renders them.
const STANDARDS: &[(&str, &str)] = &[
    ("-ansiC", "ANSI X3.159-1989 (\u{201c}ANSI C89\u{201d})"),
    ("-ansiC-89", "ANSI X3.159-1989 (\u{201c}ANSI C89\u{201d})"),
    (
        "-ieee1275-94",
        "IEEE Std 1275-1994 (\u{201c}Open Firmware\u{201d})",
    ),
    ("-ieee754", "IEEE Std 754-1985"),
    ("-iso8601", "ISO 8601"),
    ("-iso8802-3", "ISO 8802-3: 1989"),
    (
        "-iso9945-1-90",
        "ISO/IEC 9945-1:1990 (\u{201c}POSIX.1\u{201d})",
    ),
    (
        "-iso9945-1-96",
        "ISO/IEC 9945-1:1996 (\u{201c}POSIX.1\u{201d})",
    ),
    (
        "-iso9945-2-93",
        "ISO/IEC 9945-2:1993 (\u{201c}POSIX.2\u{201d})",
    ),
    ("-isoC", "ISO/IEC 9899:1990 (\u{201c}ISO C90\u{201d})"),
    ("-isoC-2011", "ISO/IEC 9899:2011 (\u{201c}ISO C11\u{201d})"),
    ("-isoC-2023", "ISO/IEC 9899:2024 (\u{201c}ISO C23\u{201d})"),
    ("-isoC-90", "ISO/IEC 9899:1990 (\u{201c}ISO C90\u{201d})"),
    ("-isoC-99", "ISO/IEC 9899:1999 (\u{201c}ISO C99\u{201d})"),
    (
        "-isoC-amd1",
        "ISO/IEC 9899/AMD1:1995 (\u{201c}ISO C90, Amendment 1\u{201d})",
    ),
    (
        "-isoC-tcor1",
        "ISO/IEC 9899/TCOR1:1994 (\u{201c}ISO C90, Technical Corrigendum 1\u{201d})",
    ),
    (
        "-isoC-tcor2",
        "ISO/IEC 9899/TCOR2:1995 (\u{201c}ISO C90, Technical Corrigendum 2\u{201d})",
    ),
    ("-p1003.1", "IEEE Std 1003.1 (\u{201c}POSIX.1\u{201d})"),
    (
        "-p1003.1-2001",
        "IEEE Std 1003.1-2001 (\u{201c}POSIX.1\u{201d})",
    ),
    (
        "-p1003.1-2004",
        "IEEE Std 1003.1-2004 (\u{201c}POSIX.1\u{201d})",
    ),
    (
        "-p1003.1-2008",
        "IEEE Std 1003.1-2008 (\u{201c}POSIX.1\u{201d})",
    ),
    (
        "-p1003.1-2024",
        "IEEE Std 1003.1-2024 (\u{201c}POSIX.1\u{201d})",
    ),
    (
        "-p1003.1-88",
        "IEEE Std 1003.1-1988 (\u{201c}POSIX.1\u{201d})",
    ),
    (
        "-p1003.1-90",
        "IEEE Std 1003.1-1990 (\u{201c}POSIX.1\u{201d})",
    ),
    (
        "-p1003.1-96",
        "ISO/IEC 9945-1:1996 (\u{201c}POSIX.1\u{201d})",
    ),
    ("-p1003.1b", "IEEE Std 1003.1b (\u{201c}POSIX.1b\u{201d})"),
    (
        "-p1003.1b-93",
        "IEEE Std 1003.1b-1993 (\u{201c}POSIX.1b\u{201d})",
    ),
    (
        "-p1003.1c-95",
        "IEEE Std 1003.1c-1995 (\u{201c}POSIX.1c\u{201d})",
    ),
    (
        "-p1003.1g-2000",
        "IEEE Std 1003.1g-2000 (\u{201c}POSIX.1g\u{201d})",
    ),
    (
        "-p1003.1i-95",
        "IEEE Std 1003.1i-1995 (\u{201c}POSIX.1i\u{201d})",
    ),
    ("-p1003.2", "IEEE Std 1003.2 (\u{201c}POSIX.2\u{201d})"),
    (
        "-p1003.2-92",
        "IEEE Std 1003.2-1992 (\u{201c}POSIX.2\u{201d})",
    ),
    (
        "-p1003.2a-92",
        "IEEE Std 1003.2a-1992 (\u{201c}POSIX.2\u{201d})",
    ),
    (
        "-susv1",
        "Version 1 of the Single UNIX Specification (\u{201c}SUSv1\u{201d})",
    ),
    (
        "-susv2",
        "Version 2 of the Single UNIX Specification (\u{201c}SUSv2\u{201d})",
    ),
    (
        "-susv3",
        "Version 3 of the Single UNIX Specification (\u{201c}SUSv3\u{201d})",
    ),
    (
        "-susv4",
        "Version 4 of the Single UNIX Specification (\u{201c}SUSv4\u{201d})",
    ),
    (
        "-svid4",
        "System V Interface Definition, Fourth Edition (\u{201c}SVID4\u{201d})",
    ),
    (
        "-xbd5",
        "X/Open Base Definitions Issue 5 (\u{201c}XBD5\u{201d})",
    ),
    (
        "-xcu5",
        "X/Open Commands and Utilities Issue 5 (\u{201c}XCU5\u{201d})",
    ),
    (
        "-xcurses4.2",
        "X/Open Curses Issue 4, Version 2 (\u{201c}XCURSES4.2\u{201d})",
    ),
    (
        "-xns5",
        "X/Open Networking Services Issue 5 (\u{201c}XNS5\u{201d})",
    ),
    (
        "-xns5.2",
        "X/Open Networking Services Issue 5.2 (\u{201c}XNS5.2\u{201d})",
    ),
    (
        "-xpg3",
        "X/Open Portability Guide Issue 3 (\u{201c}XPG3\u{201d})",
    ),
    (
        "-xpg4",
        "X/Open Portability Guide Issue 4 (\u{201c}XPG4\u{201d})",
    ),
    (
        "-xpg4.2",
        "X/Open Portability Guide Issue 4, Version 2 (\u{201c}XPG4.2\u{201d})",
    ),
    (
        "-xsh5",
        "X/Open System Interfaces and Headers Issue 5 (\u{201c}XSH5\u{201d})",
    ),
];

fn standard(name: &str) -> Option<&'static str> {
    STANDARDS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, text)| *text)
}

const OS_NAMES: &[(&str, &str)] = &[
    ("Bsx", "BSD/OS"),
    ("Dx", "DragonFly"),
    ("Fx", "FreeBSD"),
    ("Nx", "NetBSD"),
    ("Ox", "OpenBSD"),
    ("Ux", "UNIX"),
];

struct Seq<'a> {
    toks: &'a [Tok],
    pos: usize,
    /// Literal text stops here; the closing delimiters after it belong to
    /// the enclosing macro.
    tail: usize,
    b: Builder,
    context: &'a Context,
    line: usize,
    /// Inside enclosures and headings an opening delimiter attaches only to
    /// literal words that are closed again; elsewhere it always attaches.
    enclosed: bool,
    /// Trailing delimiters of a nested enclosure, for the enclosing one.
    hoisted: Vec<String>,
}

impl<'a> Seq<'a> {
    fn new(toks: &'a [Tok], tail: usize, context: &'a Context, line: usize) -> Self {
        Self {
            toks,
            pos: 0,
            tail,
            b: Builder {
                spacing_off: context.spacing_off,
                ..Builder::default()
            },
            context,
            line,
            enclosed: false,
            hoisted: Vec::new(),
        }
    }

    fn peek(&self) -> Option<&'a Tok> {
        self.toks.get(self.pos)
    }

    fn run(&mut self) -> Result<(), ParseError> {
        while let Some(tok) = self.peek() {
            match tok {
                Tok::Macro(name) => {
                    self.pos += 1;
                    self.call(name)?;
                }
                _ => {
                    if self.pos >= self.tail {
                        break;
                    }
                    self.plain_step(self.tail);
                }
            }
        }
        Ok(())
    }

    /// One item of literal text outside any semantic macro.
    /// One literal-text item. Free text (not owned by a macro) stops at
    /// `limit`, before trailing delimiters an enclosure hoists.
    fn plain_step(&mut self, limit: usize) {
        match &self.toks[self.pos] {
            Tok::Lit(text) => {
                self.b.word(Inlines::str(text.clone()));
                self.pos += 1;
            }
            Tok::Close(text) => {
                self.b.close(text);
                self.pos += 1;
            }
            Tok::Middle(text) => {
                self.b.plain_middle(text);
                self.pos += 1;
            }
            Tok::Open(_) => {
                let mut opens = String::new();
                while let Some(Tok::Open(text)) = self.peek() {
                    opens.push_str(text);
                    self.pos += 1;
                }
                let mut index = self.pos;
                while self.toks.get(index).is_some_and(Tok::is_lit) {
                    index += 1;
                }
                let closed = index > self.pos
                    && index < limit
                    && matches!(self.toks.get(index), Some(Tok::Close(_)));
                if closed || !self.enclosed {
                    self.b.open(&opens);
                } else {
                    self.b.word(Inlines::str(opens));
                }
            }
            Tok::Macro(_) => {}
        }
    }

    /// Literal words that belong to a macro (`No`, `Tn`, `Ox`, ...),
    /// including their trailing delimiters.
    fn owned_text(&mut self) {
        while self.peek().is_some_and(|tok| !matches!(tok, Tok::Macro(_))) {
            self.plain_step(self.toks.len());
        }
    }

    fn lits(&mut self) -> Vec<String> {
        let mut lits = Vec::new();
        while let Some(Tok::Lit(text)) = self.peek() {
            lits.push(text.clone());
            self.pos += 1;
        }
        lits
    }

    fn closes(&mut self) {
        while let Some(tok) = self.peek() {
            match tok {
                Tok::Close(text) => self.b.close(text),
                Tok::Middle(text) => self.b.middle(text),
                _ => break,
            }
            self.pos += 1;
        }
    }

    fn call(&mut self, name: &str) -> Result<(), ParseError> {
        if let Some(style) = style(name) {
            self.semantic(name, style);
            return Ok(());
        }
        if let Some((open, close)) = enclosure(name) {
            let (inner, tail) = self.enclosed()?;
            let mut item = Inlines::str(open);
            item.append(inner);
            item.push(Inline::Str(close.to_owned()));
            self.finish_enclosure(item, tail);
            return Ok(());
        }
        if let Some((opening, text)) = part_enclosure(name) {
            if opening {
                self.b.open_part(Inline::Str(text.to_owned()));
            } else {
                self.b.close_part(Inline::Str(text.to_owned()));
            }
            return Ok(());
        }
        if let Some((_, text)) = OS_NAMES.iter().find(|(macro_name, _)| *macro_name == name) {
            self.b.word(super::inlines::text(text));
            self.owned_text();
            return Ok(());
        }
        match name {
            "Dq" | "Sq" => {
                let (inner, tail) = self.enclosed()?;
                let kind = if name == "Dq" {
                    QuoteType::DoubleQuote
                } else {
                    QuoteType::SingleQuote
                };
                self.finish_enclosure(Inlines::one(Inline::Quoted(kind, inner.into_vec())), tail);
            }
            "Ql" => {
                let (inner, tail) = self.enclosed()?;
                let item = Inlines::one(code("Ql", stringify(&inner.into_vec())));
                self.finish_enclosure(item, tail);
            }
            "No" | "Tn" => self.owned_text(),
            "Xo" | "Xc" | "Ta" => {}
            "Do" => self.b.open_part(markers::open(Marker::DoubleQuote)),
            "Dc" => self.b.close_part(markers::close(Marker::DoubleQuote)),
            "So" => self.b.open_part(markers::open(Marker::SingleQuote)),
            "Sc" => self.b.close_part(markers::close(Marker::SingleQuote)),
            "Eo" => {
                if let Some(tok) = self.peek() {
                    self.pos += 1;
                    self.b.open_part(Inline::Str(tok.text().to_owned()));
                }
            }
            "Ec" => {
                if let Some(tok) = self.peek() {
                    self.pos += 1;
                    self.b.close_part(Inline::Str(tok.text().to_owned()));
                }
            }
            "St" => {
                let Some(tok) = self.peek() else {
                    return Err(self.error("unexpected end of St: expecting a standard"));
                };
                self.pos += 1;
                if let Some(name) = standard(tok.text()) {
                    self.b.word(super::inlines::text(name));
                }
                // Delimiters after a standard are spaced like words.
                while let Some(Tok::Close(text) | Tok::Middle(text)) = self.peek() {
                    self.b.word(Inlines::str(text.clone()));
                    self.pos += 1;
                }
            }
            "Ns" => {
                self.b.nospace = true;
                self.b.glue = true;
            }
            "Ap" => {
                self.b.apostrophe_start |= !self.b.started;
                self.b.close("'");
                self.b.nospace = true;
                self.b.glue = true;
            }
            "Pf" => {
                if let Some(tok) = self.peek() {
                    self.pos += 1;
                    self.b.word(Inlines::str(tok.text()));
                    self.b.nospace = true;
                    self.b.glue = true;
                }
            }
            "Nm" => {
                self.opens();
                let lits = self.lits();
                let text = if lits.is_empty() {
                    self.context.name.clone().unwrap_or_default()
                } else {
                    lits.join(" ")
                };
                self.b.word(Inlines::one(code("Nm", text)));
                self.closes();
            }
            "In" => {
                self.opens();
                if let Some(Tok::Lit(text)) = self.peek() {
                    self.pos += 1;
                    self.b.word(Inlines::one(code("In", format!("<{text}>"))));
                }
                self.closes();
            }
            "Xr" => {
                self.opens();
                let page = match self.peek() {
                    Some(Tok::Lit(text)) => text.clone(),
                    _ => return Err(self.error("unexpected end of Xr: expecting Xr manual name")),
                };
                self.pos += 1;
                let section = match self.peek() {
                    Some(Tok::Lit(text)) => text.clone(),
                    _ => {
                        return Err(self.error("unexpected end of Xr: expecting Xr manual section"));
                    }
                };
                self.pos += 1;
                let item = span("Xr", vec![Inline::Str(format!("{page}({section})"))]);
                self.b.word(Inlines::one(item));
                self.closes();
            }
            "Lk" => {
                self.opens();
                let lits = self.lits();
                let Some((url, label)) = lits.split_first() else {
                    return Err(self.error("unexpected end of Lk: expecting a link target"));
                };
                let label = if label.is_empty() {
                    vec![Inline::Str(url.clone())]
                } else {
                    words(label).into_vec()
                };
                self.b.word(Inlines::one(Inline::Link(
                    Attr::empty(),
                    label,
                    Target {
                        url: url.clone(),
                        title: String::new(),
                    },
                )));
                self.closes();
            }
            "Mt" => {
                self.opens();
                let lits = self.lits();
                if !lits.is_empty() {
                    self.b.word(Inlines::one(Inline::Link(
                        Attr::empty(),
                        words(&lits).into_vec(),
                        Target {
                            url: format!("mailto:{}", lits.join(" ")),
                            title: String::new(),
                        },
                    )));
                }
                self.closes();
            }
            "Fn" => self.function()?,
            "At" => {
                let version = match self.peek() {
                    Some(Tok::Lit(version)) => att_version(version),
                    _ => None,
                };
                if version.is_some() {
                    self.pos += 1;
                }
                let name = version.unwrap_or_else(|| "AT&T UNIX".to_owned());
                self.b.word(super::inlines::text(&name));
                self.owned_text();
            }
            "Bx" => {
                let lits = self.lits();
                let mut text = String::new();
                if let Some(version) = lits.first() {
                    text.push_str(version);
                }
                text.push_str("BSD");
                if let Some(variant) = lits.get(1) {
                    text.push('-');
                    let mut chars = variant.chars();
                    if let Some(first) = chars.next() {
                        text.extend(first.to_uppercase());
                        text.push_str(chars.as_str());
                    }
                }
                self.b.word(Inlines::str(text));
                self.owned_text();
            }
            // Callable macros without output consume the rest of the line.
            _ => self.pos = self.toks.len(),
        }
        Ok(())
    }

    fn opens(&mut self) -> bool {
        let mut opened = false;
        while let Some(Tok::Open(text)) = self.peek() {
            self.b.open(text);
            self.pos += 1;
            opened = true;
        }
        opened
    }

    fn semantic(&mut self, name: &str, style: Style) {
        loop {
            let opened = self.opens();
            let lits = self.lits();
            if lits.is_empty() {
                match style {
                    Style::Flag => {
                        if matches!(self.peek(), Some(Tok::Macro(next)) if next == "Fl") {
                            self.b.fl_prefix.push('-');
                        } else {
                            let text = format!("-{}", std::mem::take(&mut self.b.fl_prefix));
                            self.b.word(Inlines::one(code("Fl", text)));
                            if matches!(self.peek(), Some(Tok::Macro(_))) {
                                self.b.nospace = true;
                            }
                        }
                    }
                    Style::Code(_)
                        if name == "Ar"
                            && (opened
                                || matches!(self.peek(), Some(Tok::Close(_) | Tok::Middle(_)))) =>
                    {
                        self.b.word(Inlines::one(code("variable", "file ...")));
                    }
                    _ => {}
                }
            } else {
                match style {
                    Style::Code(class) => self.b.word(Inlines::one(code(class, lits.join(" ")))),
                    Style::Flag => {
                        for lit in lits {
                            let prefix = std::mem::take(&mut self.b.fl_prefix);
                            self.b
                                .word(Inlines::one(code("Fl", format!("{prefix}-{lit}"))));
                        }
                    }
                    Style::Emph => self
                        .b
                        .word(Inlines::one(Inline::Emph(words(&lits).into_vec()))),
                    Style::Strong => self
                        .b
                        .word(Inlines::one(Inline::Strong(words(&lits).into_vec()))),
                    Style::Span(class) => self
                        .b
                        .word(Inlines::one(span(class, words(&lits).into_vec()))),
                }
            }
            self.closes();
            if !matches!(self.peek(), Some(Tok::Lit(_) | Tok::Open(_))) {
                break;
            }
        }
    }

    /// `Fn name args...`: the function name, then its arguments in
    /// parentheses separated by commas.
    fn function(&mut self) -> Result<(), ParseError> {
        self.opens();
        let lits = self.lits();
        let Some((name, args)) = lits.split_first() else {
            return Err(self.error("unexpected end of Fn: expecting a function name"));
        };
        let mut item = Inlines::one(code("Fn", name.clone()));
        item.push(Inline::Str("(".to_owned()));
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                item.push(Inline::Str(",".to_owned()));
                item.push(Inline::Space);
            }
            item.push(code("variable", arg.clone()));
        }
        item.push(Inline::Str(")".to_owned()));
        self.b.word(item);
        self.closes();
        Ok(())
    }

    /// Parse the rest of the line as the content of an enclosure. Returns
    /// the content and the trailing closing delimiters left outside it.
    fn enclosed(&mut self) -> Result<(Inlines, Vec<String>), ParseError> {
        let rest = &self.toks[self.pos..];
        self.pos = self.toks.len();
        let (lead, inner, tail) = enclose(rest, self.context, self.line)?;
        for tok in lead {
            match tok {
                Tok::Middle(text) => self.b.plain_middle(text),
                other => self.b.open(other.text()),
            }
        }
        Ok((inner, tail))
    }

    fn finish_enclosure(&mut self, item: Inlines, tail: Vec<String>) {
        self.b.word(item);
        if self.enclosed {
            // Trailing delimiters move out through every enclosure level.
            self.hoisted.extend(tail);
        } else {
            for text in tail {
                self.b.close(&text);
            }
        }
    }

    fn error(&self, message: &str) -> ParseError {
        ParseError::new(self.line, message)
    }
}

/// Split enclosure content into hoisted leading delimiters, the parsed
/// content and hoisted trailing closing delimiters.
fn enclose<'a>(
    toks: &'a [Tok],
    context: &Context,
    line: usize,
) -> Result<(&'a [Tok], Inlines, Vec<String>), ParseError> {
    let lead_len = toks
        .iter()
        .take_while(|tok| matches!(tok, Tok::Open(_) | Tok::Middle(_)))
        .count();
    let (lead, body) = toks.split_at(lead_len);
    // Trailing closing delimiters of free text are hoisted; a macro that
    // owns its arguments keeps the delimiters that follow them.
    let tail_start = body.len()
        - body
            .iter()
            .rev()
            .take_while(|tok| matches!(tok, Tok::Close(_)))
            .count();
    let mut seq = Seq::new(body, tail_start, context, line);
    seq.enclosed = true;
    seq.run()?;
    let mut tail = std::mem::take(&mut seq.hoisted);
    tail.extend(body[seq.pos..].iter().map(|tok| tok.text().to_owned()));
    Ok((lead, seq.b.out, tail))
}

/// Inlines of a whole control line whose macro is inline (`.Ar x`, ...).
pub(super) fn macro_line(
    toks: &[Tok],
    context: &Context,
    line: usize,
) -> Result<LineInlines, ParseError> {
    let mut seq = Seq::new(toks, toks.len(), context, line);
    seq.run()?;
    Ok(LineInlines {
        open_end: seq.b.open_end,
        close_start: seq.b.close_start,
        apostrophe_start: seq.b.apostrophe_start,
        glue_end: seq.b.glue,
        text_line: false,
        inlines: seq.b.out,
    })
}

/// Literal text with inline macros, without enclosure hoisting (`It`
/// heads, `No`).
pub(super) fn plain(toks: &[Tok], context: &Context, line: usize) -> Result<Inlines, ParseError> {
    Ok(macro_line(toks, context, line)?.inlines)
}

/// Section heading and `D1`/`Dl` text: literal text with inline macros, where leading
/// opening and trailing closing delimiters sit outside the text.
pub(super) fn heading(toks: &[Tok], context: &Context, line: usize) -> Result<Inlines, ParseError> {
    let (lead, inner, tail) = enclose(toks, context, line)?;
    let mut b = Builder::default();
    for tok in lead {
        match tok {
            Tok::Middle(text) => b.plain_middle(text),
            other => b.open(other.text()),
        }
    }
    b.word(inner);
    for text in tail {
        b.close(&text);
    }
    Ok(b.out)
}
