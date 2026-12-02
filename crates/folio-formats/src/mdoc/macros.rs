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
use folio_core::model::{Attr, Inline, QuoteType, Target};

/// Document-wide state the inline macros read.
#[derive(Debug, Default)]
pub(super) struct Context {
    /// The utility name from the first `Nm` of the NAME section.
    pub(super) name: Option<String>,
}

/// One control line's inlines, plus the delimiter state that decides how
/// it joins neighbouring lines (`Oo` at the end of a line, `Oc` at the
/// start of the next).
#[derive(Debug, Default)]
pub(super) struct LineInlines {
    pub(super) inlines: Inlines,
    pub(super) open_end: bool,
    pub(super) close_start: bool,
}

#[derive(Debug, Default)]
struct Builder {
    out: Inlines,
    started: bool,
    nospace: bool,
    close_start: bool,
    fl_prefix: String,
}

impl Builder {
    fn word(&mut self, item: Inlines) {
        if item.is_empty() {
            return;
        }
        if self.started && !self.nospace {
            self.out.push(Inline::Space);
        }
        self.out.append(item);
        self.started = true;
        self.nospace = false;
    }

    fn open(&mut self, text: &str) {
        self.word(Inlines::str(text));
        self.nospace = true;
    }

    fn close(&mut self, text: &str) {
        if !self.started {
            self.close_start = true;
        }
        self.out.push(Inline::Str(text.to_owned()));
        self.started = true;
        self.nospace = false;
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
}

impl<'a> Seq<'a> {
    fn new(toks: &'a [Tok], tail: usize, context: &'a Context, line: usize) -> Self {
        Self {
            toks,
            pos: 0,
            tail,
            b: Builder::default(),
            context,
            line,
            enclosed: false,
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
                    self.plain_step();
                }
            }
        }
        Ok(())
    }

    /// One item of literal text outside any semantic macro.
    fn plain_step(&mut self) {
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
                    && index < self.tail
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
                self.b.open(text);
            } else {
                self.b.close(text);
            }
            return Ok(());
        }
        if let Some((_, text)) = OS_NAMES.iter().find(|(macro_name, _)| *macro_name == name) {
            self.b.word(super::inlines::text(text));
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
            "No" | "Tn" | "Xo" | "Xc" | "Ta" => {}
            "Ns" => self.b.nospace = true,
            "Ap" => {
                self.b.close("'");
                self.b.nospace = true;
            }
            "Pf" => {
                if let Some(tok) = self.peek() {
                    self.pos += 1;
                    self.b.word(Inlines::str(tok.text()));
                    self.b.nospace = true;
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
        for text in tail {
            self.b.close(&text);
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
    let tail_start = body.len()
        - body
            .iter()
            .rev()
            .take_while(|tok| matches!(tok, Tok::Close(_)))
            .count();
    let mut seq = Seq::new(body, tail_start, context, line);
    seq.enclosed = true;
    seq.run()?;
    let tail = body[seq.pos..]
        .iter()
        .map(|tok| tok.text().to_owned())
        .collect();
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
        open_end: seq.b.nospace && seq.b.started,
        close_start: seq.b.close_start,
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
