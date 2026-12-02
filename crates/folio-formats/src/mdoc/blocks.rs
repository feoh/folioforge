//! Block structure of an mdoc page: the `Dd`/`Dt`/`Os` prologue, sections,
//! paragraphs, the NAME and SYNOPSIS conventions, `Bl` lists and `Bd`
//! displays.
use super::ParseError;
use super::escape::unescape;
use super::inlines::{Inlines, stringify, text};
use super::lex::{Line, MacroLine, Tok, tokens};
use super::macros::{self, Context, LineInlines};
use folio_core::model::{
    Attr, Block, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, MetaValue,
};
use std::collections::BTreeMap;

/// Nesting limit for `Bl`/`Bd` blocks; deeper input is rejected rather
/// than risking the stack.
pub(super) const MAX_NESTING: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scope {
    Top,
    Item,
    Display,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ListKind {
    Tag,
    Bullet,
    Enum,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DisplayKind {
    Literal,
    Unfilled,
    Filled,
}

pub(super) struct Parser {
    lines: Vec<Line>,
    pos: usize,
    context: Context,
    section: String,
    depth: usize,
}

/// Paragraph and synopsis line accumulation inside one block scope.
#[derive(Default)]
struct Pending {
    para: Option<Inlines>,
    open_end: bool,
    synopsis: Option<Vec<Inlines>>,
}

impl Pending {
    fn add(&mut self, line: LineInlines) {
        let empty = line.inlines.is_empty();
        let attached = self.open_end || line.close_start;
        let target = match self.synopsis.as_mut() {
            Some(lines) => lines.last_mut().expect("synopsis blocks start with a line"),
            None => self.para.get_or_insert_with(Inlines::new),
        };
        join(target, line.inlines, attached);
        if !empty {
            self.open_end = line.open_end;
        }
    }

    fn line_break(&mut self) {
        let target = match self.synopsis.as_mut() {
            Some(lines) => lines.last_mut().expect("synopsis blocks start with a line"),
            None => self.para.get_or_insert_with(Inlines::new),
        };
        target.push(Inline::LineBreak);
        self.open_end = false;
    }

    fn flush(&mut self, out: &mut Vec<Block>) {
        if let Some(para) = self.para.take() {
            out.push(Block::Para(para.into_vec()));
        }
        if let Some(lines) = self.synopsis.take() {
            out.push(Block::LineBlock(
                lines.into_iter().map(Inlines::into_vec).collect(),
            ));
        }
        self.open_end = false;
    }
}

fn join(target: &mut Inlines, line: Inlines, attached: bool) {
    if line.is_empty() {
        return;
    }
    if !target.is_empty() && !attached {
        target.push(Inline::Space);
    }
    target.append(line);
}

fn display_attr() -> Attr {
    Attr {
        identifier: String::new(),
        classes: vec!["display".to_owned()],
        key_values: Vec::new(),
    }
}

impl Parser {
    pub(super) fn new(lines: Vec<Line>) -> Self {
        Self {
            lines,
            pos: 0,
            context: Context::default(),
            section: String::new(),
            depth: 0,
        }
    }

    fn peek(&self) -> Option<&Line> {
        self.lines.get(self.pos)
    }

    fn skip_empty(&mut self) {
        while matches!(self.peek(), Some(Line::Empty)) {
            self.pos += 1;
        }
    }

    fn line_number(&self) -> usize {
        self.pos + 1
    }

    fn peek_macro(&self) -> Option<&MacroLine> {
        match self.peek() {
            Some(Line::Macro(line)) => Some(line),
            _ => None,
        }
    }

    /// `Dd date`, `Dt TITLE SECTION [ARCH]` and an argument-less `Os` at
    /// the start of the page become metadata.
    pub(super) fn prologue(&mut self) -> Result<BTreeMap<String, MetaValue>, ParseError> {
        let mut meta = BTreeMap::new();
        self.skip_empty();
        let Some(dd) = self.peek_macro().filter(|line| line.name == "Dd").cloned() else {
            return Ok(meta);
        };
        self.pos += 1;
        let date: Vec<String> = dd.args.iter().map(|arg| unescape(arg)).collect();
        meta.insert(
            "date".to_owned(),
            MetaValue::Inlines(text(&date.join(" ")).into_vec()),
        );
        self.skip_empty();
        let dt = self
            .peek_macro()
            .filter(|line| line.name == "Dt")
            .cloned()
            .ok_or_else(|| self.unexpected("expecting Dt after Dd"))?;
        if !(2..=3).contains(&dt.args.len()) {
            return Err(ParseError::new(
                dt.number,
                "unexpected Dt arguments: expecting a title, a section and an optional architecture",
            ));
        }
        self.pos += 1;
        for (key, arg) in ["title", "section", "architecture"].iter().zip(&dt.args) {
            meta.insert(
                (*key).to_owned(),
                MetaValue::Inlines(text(&unescape(arg)).into_vec()),
            );
        }
        self.skip_empty();
        match self.peek_macro() {
            Some(line) if line.name == "Os" && line.args.is_empty() => self.pos += 1,
            Some(line) if line.name == "Os" => {
                return Err(ParseError::new(
                    line.number,
                    format!("unexpected Os argument {:?}", line.args[0]),
                ));
            }
            _ => return Err(self.unexpected("expecting Os after Dt")),
        }
        Ok(meta)
    }

    fn unexpected(&self, expecting: &str) -> ParseError {
        let found = match self.peek() {
            None => "end of input".to_owned(),
            Some(Line::Macro(line)) => format!("macro {:?}", line.name),
            Some(Line::Text(text)) => format!("text {text:?}"),
            Some(Line::Blank) => "blank line".to_owned(),
            Some(Line::Empty) => "empty request".to_owned(),
        };
        ParseError::new(
            self.line_number().min(self.lines.len().max(1)),
            format!("unexpected {found}; {expecting}"),
        )
    }

    pub(super) fn document(&mut self) -> Result<Vec<Block>, ParseError> {
        self.blocks(Scope::Top)
    }

    fn blocks(&mut self, scope: Scope) -> Result<Vec<Block>, ParseError> {
        let mut out = Vec::new();
        let mut pending = Pending::default();
        loop {
            let Some(line) = self.peek().cloned() else {
                if scope != Scope::Top {
                    return Err(self.unexpected("expecting El or Ed"));
                }
                break;
            };
            match line {
                Line::Blank => {
                    pending.flush(&mut out);
                    self.pos += 1;
                }
                Line::Empty => self.pos += 1,
                Line::Text(raw) => {
                    self.pos += 1;
                    pending.add(LineInlines {
                        inlines: text(&unescape(&raw)),
                        ..LineInlines::default()
                    });
                }
                Line::Macro(line) => {
                    match (scope, line.name.as_str()) {
                        (Scope::Item, "It" | "El") | (Scope::Display, "Ed") => break,
                        _ => {}
                    }
                    self.pos += 1;
                    self.macro_block(&line, scope, &mut pending, &mut out)?;
                }
            }
        }
        pending.flush(&mut out);
        Ok(out)
    }

    fn macro_block(
        &mut self,
        line: &MacroLine,
        scope: Scope,
        pending: &mut Pending,
        out: &mut Vec<Block>,
    ) -> Result<(), ParseError> {
        let toks = tokens(&line.args);
        match line.name.as_str() {
            "Sh" | "Ss" => {
                pending.flush(out);
                let heading = macros::heading(&toks, &self.context, line.number)?.into_vec();
                let level = if line.name == "Sh" { 1 } else { 2 };
                if level == 1 {
                    self.section = stringify(&heading);
                }
                out.push(Block::Header(level, Attr::empty(), heading));
                if level == 1 && self.section == "NAME" {
                    self.name_section(out)?;
                }
            }
            "Pp" | "Lp" | "sp" => pending.flush(out),
            "br" => pending.line_break(),
            "Bl" => {
                pending.flush(out);
                let list = self.nested(|parser| parser.list(line))?;
                out.push(list);
            }
            "Bd" => {
                pending.flush(out);
                let display = self.nested(|parser| parser.display(line))?;
                out.push(display);
            }
            "D1" => {
                pending.flush(out);
                let inlines = macros::heading(&toks, &self.context, line.number)?;
                out.push(Block::Div(
                    display_attr(),
                    vec![Block::Plain(inlines.into_vec())],
                ));
            }
            "Dl" => {
                pending.flush(out);
                let inlines = macros::heading(&toks, &self.context, line.number)?;
                out.push(Block::CodeBlock(
                    Attr::empty(),
                    stringify(&inlines.into_vec()),
                ));
            }
            "Nd" => {
                pending.flush(out);
                if self.section == "NAME" {
                    out.push(Block::Para(description(&toks, line.number)?.into_vec()));
                }
            }
            "Ex" => pending.add(LineInlines {
                inlines: self.exit_status(&toks, line.number)?,
                ..LineInlines::default()
            }),
            "Rv" => pending.add(LineInlines {
                inlines: self.return_values(&toks, line.number)?,
                ..LineInlines::default()
            }),
            "Lb" => {
                let mut inlines = Inlines::str("library");
                let rest = match toks.split_first() {
                    Some((library, rest)) => {
                        inlines.push(Inline::Space);
                        inlines.push(Inline::Quoted(
                            folio_core::model::QuoteType::DoubleQuote,
                            vec![Inline::Str(library.text().to_owned())],
                        ));
                        rest
                    }
                    None => &[][..],
                };
                let rest = macros::plain(rest, &self.context, line.number)?;
                join(&mut inlines, rest, false);
                pending.add(LineInlines {
                    inlines,
                    ..LineInlines::default()
                });
            }
            "Fd" => {
                let raw: Vec<&str> = toks.iter().map(Tok::text).collect();
                pending.add(LineInlines {
                    inlines: Inlines::one(Inline::Code(
                        Attr {
                            identifier: String::new(),
                            classes: vec!["Fd".to_owned()],
                            key_values: Vec::new(),
                        },
                        raw.join(" "),
                    )),
                    ..LineInlines::default()
                });
            }
            "Bk" | "Ek" | "Sm" => {}
            "Nm" if scope == Scope::Top && self.section == "SYNOPSIS" && pending.para.is_none() => {
                let mut all = vec![Tok::Macro("Nm".to_owned())];
                all.extend(toks);
                let inlines = macros::macro_line(&all, &self.context, line.number)?;
                pending
                    .synopsis
                    .get_or_insert_with(Vec::new)
                    .push(Inlines::new());
                pending.open_end = false;
                pending.add(inlines);
            }
            name if is_inline_macro(name) => {
                let mut all = vec![Tok::Macro(name.to_owned())];
                all.extend(toks);
                let inlines = macros::macro_line(&all, &self.context, line.number)?;
                pending.add(inlines);
            }
            // Unknown and presentation-only requests end the paragraph and
            // produce nothing.
            _ => pending.flush(out),
        }
        Ok(())
    }

    fn nested(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<Block, ParseError>,
    ) -> Result<Block, ParseError> {
        if self.depth >= MAX_NESTING {
            return Err(ParseError::new(
                self.line_number(),
                format!("unexpected nesting deeper than {MAX_NESTING} levels"),
            ));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    /// The NAME section: `Nm` lines followed by `Nd` form one paragraph.
    fn name_section(&mut self, out: &mut Vec<Block>) -> Result<(), ParseError> {
        self.skip_empty();
        if self.peek_macro().is_none_or(|line| line.name != "Nm") {
            return Ok(());
        }
        let mut para = Inlines::new();
        while let Some(line) = self.peek_macro().filter(|line| line.name == "Nm").cloned() {
            self.pos += 1;
            let toks = tokens(&line.args);
            let mut index = 0;
            loop {
                let mut names = Vec::new();
                while let Some(Tok::Lit(name)) = toks.get(index) {
                    names.push(name.clone());
                    index += 1;
                }
                if names.is_empty() {
                    return Err(ParseError::new(
                        line.number,
                        "unexpected end of Nm: expecting a name",
                    ));
                }
                let name = names.join(" ");
                if self.context.name.is_none() {
                    self.context.name = Some(name.clone());
                }
                let mut delimiters = String::new();
                while let Some(Tok::Close(text) | Tok::Middle(text)) = toks.get(index) {
                    delimiters.push_str(text);
                    index += 1;
                }
                if !para.is_empty() {
                    para.push(Inline::Space);
                }
                para.push(Inline::Code(Attr::empty(), name));
                para.push(Inline::Str(delimiters));
                match toks.get(index) {
                    None => break,
                    Some(Tok::Lit(_)) => {}
                    Some(other) => {
                        return Err(ParseError::new(
                            line.number,
                            format!("unexpected {:?} in a NAME section Nm", other.text()),
                        ));
                    }
                }
            }
            self.skip_empty();
        }
        let nd = self
            .peek_macro()
            .filter(|line| line.name == "Nd")
            .cloned()
            .ok_or_else(|| self.unexpected("expecting Nd after the NAME section's Nm"))?;
        self.pos += 1;
        para.append(description(&tokens(&nd.args), nd.number)?);
        out.push(Block::Para(para.into_vec()));
        Ok(())
    }

    fn list(&mut self, line: &MacroLine) -> Result<Block, ParseError> {
        let mut kind = None;
        let mut args = line.args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-tag" | "-diag" | "-hang" | "-ohang" | "-inset" => kind = Some(ListKind::Tag),
                "-bullet" | "-dash" | "-hyphen" | "-item" => kind = Some(ListKind::Bullet),
                "-enum" => kind = Some(ListKind::Enum),
                "-width" | "-offset" => {
                    args.next();
                }
                "-compact" => {}
                other => {
                    return Err(ParseError::new(
                        line.number,
                        format!("unexpected Bl argument {other:?}"),
                    ));
                }
            }
        }
        let Some(kind) = kind else {
            return Err(ParseError::new(
                line.number,
                "unexpected Bl without a list type",
            ));
        };
        let mut heads = Vec::new();
        let mut bodies = Vec::new();
        loop {
            match self.peek().cloned() {
                None => return Err(self.unexpected("expecting It or El")),
                Some(Line::Blank | Line::Empty) => self.pos += 1,
                Some(Line::Macro(item)) if item.name == "El" => {
                    self.pos += 1;
                    break;
                }
                Some(Line::Macro(item)) if item.name == "It" => {
                    self.pos += 1;
                    let toks = tokens(&item.args);
                    match kind {
                        ListKind::Tag => {
                            if toks.is_empty() {
                                return Err(ParseError::new(
                                    item.number,
                                    "unexpected It without a tag",
                                ));
                            }
                            heads.push(self.item_head(&toks, item.number)?);
                        }
                        ListKind::Bullet | ListKind::Enum if !toks.is_empty() => {
                            return Err(ParseError::new(
                                item.number,
                                format!("unexpected It argument {:?}", toks[0].text()),
                            ));
                        }
                        _ => {}
                    }
                    bodies.push(self.blocks(Scope::Item)?);
                }
                Some(_) => return Err(self.unexpected("expecting It or El")),
            }
        }
        Ok(match kind {
            ListKind::Tag => Block::DefinitionList(
                heads
                    .into_iter()
                    .zip(bodies)
                    .map(|(head, body)| (head, vec![body]))
                    .collect(),
            ),
            ListKind::Bullet => Block::BulletList(bodies),
            ListKind::Enum => Block::OrderedList(
                ListAttributes {
                    start: 1,
                    style: ListNumberStyle::DefaultStyle,
                    delimiter: ListNumberDelimiter::DefaultDelim,
                },
                bodies,
            ),
        })
    }

    /// A tag list head; `Xo` continues it over the following lines up to
    /// the line ending in `Xc`.
    fn item_head(&mut self, toks: &[Tok], number: usize) -> Result<Vec<Inline>, ParseError> {
        let mut head = macros::plain(toks, &self.context, number)?;
        if matches!(toks.last(), Some(Tok::Macro(name)) if name == "Xo") {
            loop {
                match self.peek().cloned() {
                    None => return Err(self.unexpected("expecting Xc")),
                    Some(Line::Macro(line)) => {
                        self.pos += 1;
                        let mut all = Vec::new();
                        if line.name != "Xc" {
                            all.push(Tok::Macro(line.name.clone()));
                        }
                        all.extend(tokens(&line.args));
                        let done = line.name == "Xc"
                            || matches!(all.last(), Some(Tok::Macro(name)) if name == "Xc");
                        let inlines = macros::plain(&all, &self.context, line.number)?;
                        join(&mut head, inlines, false);
                        if done {
                            break;
                        }
                    }
                    Some(Line::Text(raw)) => {
                        self.pos += 1;
                        join(&mut head, text(&unescape(&raw)), false);
                    }
                    Some(Line::Blank | Line::Empty) => self.pos += 1,
                }
            }
        }
        Ok(head.into_vec())
    }

    fn display(&mut self, line: &MacroLine) -> Result<Block, ParseError> {
        let mut kind = None;
        let mut args = line.args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-literal" => kind = Some(DisplayKind::Literal),
                "-unfilled" => kind = Some(DisplayKind::Unfilled),
                "-filled" | "-ragged" | "-centered" => kind = Some(DisplayKind::Filled),
                "-offset" => {
                    args.next();
                }
                "-compact" => {}
                other => {
                    return Err(ParseError::new(
                        line.number,
                        format!("unexpected Bd argument {other:?}"),
                    ));
                }
            }
        }
        let Some(kind) = kind else {
            return Err(ParseError::new(
                line.number,
                "unexpected Bd without a display type",
            ));
        };
        if kind == DisplayKind::Filled {
            let blocks = self.blocks(Scope::Display)?;
            self.pos += 1; // `Ed`; `blocks` fails at the end of input.
            return Ok(Block::Div(display_attr(), blocks));
        }
        let mut lines: Vec<Inlines> = Vec::new();
        let mut literal = String::new();
        loop {
            let Some(line) = self.peek().cloned() else {
                return Err(self.unexpected("expecting Ed"));
            };
            self.pos += 1;
            match line {
                Line::Macro(line) if line.name == "Ed" => break,
                Line::Macro(line) if is_inline_macro(&line.name) => {
                    let mut all = vec![Tok::Macro(line.name.clone())];
                    all.extend(tokens(&line.args));
                    let inlines = macros::plain(&all, &self.context, line.number)?;
                    literal.push_str(&stringify(&inlines.0));
                    literal.push('\n');
                    lines.push(inlines);
                }
                Line::Macro(line) => {
                    return Err(ParseError::new(
                        line.number,
                        format!(
                            "unexpected macro {:?}; expecting text lines or inline macros",
                            line.name
                        ),
                    ));
                }
                Line::Text(raw) => {
                    let text = unescape(&raw);
                    literal.push_str(&text);
                    literal.push('\n');
                    lines.push(Inlines::str(text));
                }
                Line::Blank => {
                    literal.push('\n');
                    lines.push(Inlines::new());
                }
                Line::Empty => {}
            }
        }
        Ok(match kind {
            DisplayKind::Literal => Block::CodeBlock(Attr::empty(), literal),
            _ => Block::LineBlock(lines.into_iter().map(Inlines::into_vec).collect()),
        })
    }

    fn names_or_document(&self, toks: &[Tok]) -> Vec<String> {
        let names: Vec<String> = toks.iter().map(|tok| tok.text().to_owned()).collect();
        if names.is_empty() {
            self.context.name.iter().cloned().collect()
        } else {
            names
        }
    }

    /// `Ex -std [utility ...]`.
    fn exit_status(&self, toks: &[Tok], number: usize) -> Result<Inlines, ParseError> {
        let rest = standard_flag(toks, number)?;
        let names = self.names_or_document(rest);
        let mut out = Inlines::str("The");
        out.push(Inline::Space);
        out.append(enumerate(&names, |name| {
            Inlines::one(code_class("Nm", name))
        }));
        let tail = if names.len() > 1 {
            "utilities exit 0 on success, and >0 if an error occurs."
        } else {
            "utility exits 0 on success, and >0 if an error occurs."
        };
        out.push(Inline::Space);
        out.append(text(tail));
        Ok(out)
    }

    /// `Rv -std [function ...]`.
    fn return_values(&self, toks: &[Tok], number: usize) -> Result<Inlines, ParseError> {
        let rest = standard_flag(toks, number)?;
        let names = self.names_or_document(rest);
        let mut out;
        if names.is_empty() {
            out = text("Upon successful completion, the value 0 is returned;");
        } else {
            out = Inlines::str("The");
            out.push(Inline::Space);
            out.append(enumerate(&names, |name| {
                let mut item = Inlines::one(code_class("Fn", name));
                item.push(Inline::Str("()".to_owned()));
                item
            }));
            out.push(Inline::Space);
            out.append(text(if names.len() > 1 {
                "functions return the value 0 if successful;"
            } else {
                "function returns the value 0 if successful;"
            }));
        }
        out.push(Inline::Space);
        out.append(text(
            "otherwise the value -1 is returned and the global variable",
        ));
        out.push(code_class("variable", "errno"));
        out.append(text("is set to indicate the error."));
        Ok(out)
    }
}

fn code_class(class: &str, text: &str) -> Inline {
    Inline::Code(
        Attr {
            identifier: String::new(),
            classes: vec![class.to_owned()],
            key_values: Vec::new(),
        },
        text.to_owned(),
    )
}

fn standard_flag(toks: &[Tok], number: usize) -> Result<&[Tok], ParseError> {
    match toks.split_first() {
        Some((Tok::Lit(flag), rest)) if flag == "-std" => Ok(rest),
        Some((other, _)) => Err(ParseError::new(
            number,
            format!("unexpected {:?}; expecting -std", other.text()),
        )),
        None => Err(ParseError::new(
            number,
            "unexpected end of line; expecting -std",
        )),
    }
}

/// `a`, `a and b`, `a, b, and c`.
fn enumerate(names: &[String], item: impl Fn(&str) -> Inlines) -> Inlines {
    let mut out = Inlines::new();
    for (index, name) in names.iter().enumerate() {
        if index > 0 {
            if names.len() > 2 {
                out.push(Inline::Str(",".to_owned()));
            }
            out.push(Inline::Space);
            if index + 1 == names.len() {
                out.push(Inline::Str("and".to_owned()));
                out.push(Inline::Space);
            }
        }
        out.append(item(name));
    }
    out
}

/// `Nd` text: an em dash and the literal words; delimiters are rejected.
fn description(toks: &[Tok], number: usize) -> Result<Inlines, ParseError> {
    let mut out = Inlines::space();
    out.push(Inline::Str("\u{2014}".to_owned()));
    out.push(Inline::Space);
    for (index, tok) in toks.iter().enumerate() {
        match tok {
            Tok::Lit(text) | Tok::Macro(text) => {
                if index > 0 {
                    out.push(Inline::Space);
                }
                out.push(Inline::Str(text.clone()));
            }
            other => {
                return Err(ParseError::new(
                    number,
                    format!("unexpected delimiter {:?} in Nd", other.text()),
                ));
            }
        }
    }
    Ok(out)
}

/// Control lines parsed as inline content of the current paragraph.
fn is_inline_macro(name: &str) -> bool {
    matches!(super::lex::classify(name), Tok::Macro(_))
        && !matches!(name, "Fr" | "Ot" | "Es" | "En" | "Ta" | "Xc" | "Xo")
}
