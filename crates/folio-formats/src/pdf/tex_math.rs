//! Parse formulas with a small, closed grammar and write them anew. This is
//! not a TeX sanitizer: what the engine gets is composed of the names in the
//! tables below, of checked characters and of braces that are balanced by
//! construction. The source of a formula is never passed on.
//!
//! No token may end the surrounding math, start a comment, define, expand or
//! read anything, or scan arguments beyond its own. Every name is defined by
//! the packages that the default LaTeX template always loads. The executable,
//! command-line options, templates and includes remain trusted.

use crate::registry::FormatOptions;
use folio_core::model::{Attr, Block, Document, Inline, MetaValue};

const MAX_GROUP_DEPTH: u8 = 32;
const MAX_SOURCE_BYTES: usize = 64 * 1024;
/// How many pieces TeX may typeset for one formula. Some commands typeset
/// their argument several times, so that nesting them takes exponential time.
const MAX_TYPESET_PIECES: u32 = 200_000;
const MAX_ARRAY_COLUMNS: usize = 64;

/// Symbols that `\not` can strike out.
const RELATIONS: &[&str] = &[
    "Bumpeq",
    "Downarrow",
    "Leftarrow",
    "Leftrightarrow",
    "Lleftarrow",
    "Longleftarrow",
    "Longleftrightarrow",
    "Longrightarrow",
    "Lsh",
    "Rightarrow",
    "Rrightarrow",
    "Rsh",
    "Subset",
    "Supset",
    "Uparrow",
    "Updownarrow",
    "Vdash",
    "Vvdash",
    "approx",
    "approxeq",
    "asymp",
    "backsim",
    "backsimeq",
    "because",
    "between",
    "bowtie",
    "bumpeq",
    "circeq",
    "circlearrowleft",
    "circlearrowright",
    "cong",
    "curvearrowleft",
    "curvearrowright",
    "dashleftarrow",
    "dashrightarrow",
    "dashv",
    "doteq",
    "doteqdot",
    "downarrow",
    "downdownarrows",
    "downharpoonleft",
    "downharpoonright",
    "eqcirc",
    "equiv",
    "exists",
    "frown",
    "ge",
    "geq",
    "geqq",
    "geqslant",
    "gets",
    "gg",
    "ggg",
    "gneq",
    "gneqq",
    "gnsim",
    "gtrapprox",
    "gtrless",
    "gtrsim",
    "hookleftarrow",
    "hookrightarrow",
    "iff",
    "impliedby",
    "implies",
    "in",
    "le",
    "leadsto",
    "leftarrow",
    "leftarrowtail",
    "leftharpoondown",
    "leftharpoonup",
    "leftleftarrows",
    "leftrightarrow",
    "leftrightarrows",
    "leftrightharpoons",
    "leftrightsquigarrow",
    "leq",
    "leqq",
    "leqslant",
    "lessapprox",
    "lessgtr",
    "lesssim",
    "ll",
    "lll",
    "lneq",
    "lneqq",
    "lnsim",
    "longleftarrow",
    "longleftrightarrow",
    "longmapsto",
    "longrightarrow",
    "looparrowleft",
    "looparrowright",
    "mapsto",
    "mid",
    "models",
    "multimap",
    "nLeftarrow",
    "nLeftrightarrow",
    "nRightarrow",
    "ncong",
    "ne",
    "nearrow",
    "neq",
    "ngeq",
    "ngtr",
    "ni",
    "nleftarrow",
    "nleftrightarrow",
    "nleq",
    "nless",
    "nmid",
    "notin",
    "nparallel",
    "nprec",
    "nrightarrow",
    "nsim",
    "nsubseteq",
    "nsucc",
    "nsupseteq",
    "ntriangleleft",
    "ntriangleright",
    "nvDash",
    "nvdash",
    "nwarrow",
    "owns",
    "parallel",
    "perp",
    "pitchfork",
    "prec",
    "preccurlyeq",
    "preceq",
    "precsim",
    "propto",
    "restriction",
    "rightarrow",
    "rightarrowtail",
    "rightharpoondown",
    "rightharpoonup",
    "rightleftarrows",
    "rightleftharpoons",
    "rightrightarrows",
    "rightsquigarrow",
    "searrow",
    "sim",
    "simeq",
    "smile",
    "sqsubset",
    "sqsubseteq",
    "sqsupset",
    "sqsupseteq",
    "subset",
    "subseteq",
    "subseteqq",
    "subsetneq",
    "succ",
    "succcurlyeq",
    "succeq",
    "succsim",
    "supset",
    "supseteq",
    "supseteqq",
    "supsetneq",
    "swarrow",
    "therefore",
    "thickapprox",
    "thicksim",
    "to",
    "trianglelefteq",
    "triangleq",
    "trianglerighteq",
    "twoheadleftarrow",
    "twoheadrightarrow",
    "uparrow",
    "updownarrow",
    "upharpoonleft",
    "upharpoonright",
    "upuparrows",
    "vDash",
    "varpropto",
    "vartriangleleft",
    "vartriangleright",
    "vdash",
];

const SYMBOLS: &[&str] = &[
    "Bbbk",
    "Box",
    "Cap",
    "Cup",
    "Delta",
    "Diamond",
    "Gamma",
    "Im",
    "Lambda",
    "Omega",
    "Phi",
    "Pi",
    "Psi",
    "Re",
    "Sigma",
    "Theta",
    "Upsilon",
    "Vert",
    "Xi",
    "aleph",
    "alpha",
    "amalg",
    "angle",
    "ast",
    "backprime",
    "backslash",
    "barwedge",
    "beta",
    "beth",
    "bigcirc",
    "bigstar",
    "bigtriangledown",
    "bigtriangleup",
    "blacklozenge",
    "blacksquare",
    "blacktriangle",
    "blacktriangledown",
    "bmod",
    "bot",
    "boxdot",
    "boxminus",
    "boxplus",
    "boxtimes",
    "bullet",
    "cap",
    "cdot",
    "cdotp",
    "cdots",
    "centerdot",
    "checkmark",
    "chi",
    "circ",
    "circledast",
    "circledcirc",
    "circleddash",
    "clubsuit",
    "colon",
    "complement",
    "cup",
    "curlyvee",
    "curlywedge",
    "dag",
    "dagger",
    "daleth",
    "ddag",
    "ddagger",
    "ddots",
    "delta",
    "diagdown",
    "diagup",
    "diamond",
    "diamondsuit",
    "digamma",
    "displaystyle",
    "div",
    "divideontimes",
    "dotplus",
    "dots",
    "dotsb",
    "dotsc",
    "dotsi",
    "dotsm",
    "dotso",
    "ell",
    "emptyset",
    "enspace",
    "epsilon",
    "eta",
    "eth",
    "flat",
    "forall",
    "gamma",
    "gimel",
    "hbar",
    "heartsuit",
    "hslash",
    "imath",
    "infty",
    "intercal",
    "iota",
    "jmath",
    "kappa",
    "lVert",
    "lambda",
    "land",
    "langle",
    "lbrace",
    "lbrack",
    "lceil",
    "ldotp",
    "ldots",
    "leftthreetimes",
    "lfloor",
    "llcorner",
    "lnot",
    "lor",
    "lozenge",
    "lrcorner",
    "ltimes",
    "lvert",
    "maltese",
    "measuredangle",
    "medspace",
    "mho",
    "mp",
    "mu",
    "nabla",
    "natural",
    "neg",
    "negmedspace",
    "negthickspace",
    "negthinspace",
    "nexists",
    "nu",
    "odot",
    "omega",
    "ominus",
    "oplus",
    "oslash",
    "otimes",
    "partial",
    "phi",
    "pi",
    "pm",
    "prime",
    "psi",
    "qquad",
    "quad",
    "rVert",
    "rangle",
    "rbrace",
    "rbrack",
    "rceil",
    "rfloor",
    "rho",
    "rightthreetimes",
    "rtimes",
    "rvert",
    "scriptscriptstyle",
    "scriptstyle",
    "setminus",
    "sharp",
    "sigma",
    "spadesuit",
    "sphericalangle",
    "sqcap",
    "sqcup",
    "square",
    "star",
    "surd",
    "tau",
    "textstyle",
    "theta",
    "thickspace",
    "thinspace",
    "times",
    "top",
    "triangle",
    "triangledown",
    "triangleleft",
    "triangleright",
    "ulcorner",
    "uplus",
    "upsilon",
    "urcorner",
    "varDelta",
    "varGamma",
    "varLambda",
    "varOmega",
    "varPhi",
    "varPi",
    "varPsi",
    "varSigma",
    "varTheta",
    "varUpsilon",
    "varXi",
    "varepsilon",
    "varkappa",
    "varnothing",
    "varphi",
    "varpi",
    "varrho",
    "varsigma",
    "vartheta",
    "vartriangle",
    "vdots",
    "vee",
    "veebar",
    "vert",
    "wedge",
    "wp",
    "wr",
    "xi",
    "zeta",
];

/// What `\limits` and `\nolimits` can follow.
const OPERATORS: &[&str] = &[
    "Pr",
    "arccos",
    "arcsin",
    "arctan",
    "arg",
    "bigcap",
    "bigcup",
    "bigodot",
    "bigoplus",
    "bigotimes",
    "bigsqcup",
    "biguplus",
    "bigvee",
    "bigwedge",
    "coprod",
    "cos",
    "cosh",
    "cot",
    "coth",
    "csc",
    "deg",
    "det",
    "dim",
    "exp",
    "gcd",
    "hom",
    "idotsint",
    "iiiint",
    "iiint",
    "iint",
    "inf",
    "injlim",
    "int",
    "ker",
    "lg",
    "lim",
    "liminf",
    "limsup",
    "ln",
    "log",
    "max",
    "min",
    "oint",
    "prod",
    "projlim",
    "sec",
    "sin",
    "sinh",
    "smallint",
    "sum",
    "sup",
    "tan",
    "tanh",
    "varinjlim",
    "varliminf",
    "varlimsup",
    "varprojlim",
];

/// Characters after a backslash that stand for themselves or for a space.
const CONTROL_SYMBOLS: &[&str] = &[
    "{", "}", "|", "%", "&", "#", "_", "$", ",", ";", ":", "!", ">", " ",
];

const DELIMITER_CHARACTERS: &[&str] = &["(", ")", "[", "]", "/", "|", ".", "<", ">"];
const DELIMITERS: &[&str] = &[
    "Downarrow",
    "Uparrow",
    "Updownarrow",
    "Vert",
    "backslash",
    "downarrow",
    "lVert",
    "langle",
    "lbrace",
    "lbrack",
    "lceil",
    "lfloor",
    "llcorner",
    "lrcorner",
    "lvert",
    "rVert",
    "rangle",
    "rbrace",
    "rbrack",
    "rceil",
    "rfloor",
    "rvert",
    "ulcorner",
    "uparrow",
    "updownarrow",
    "urcorner",
    "vert",
];

/// `\big` and its relatives, which take a delimiter.
const DELIMITER_SIZES: &[&str] = &[
    "big", "Big", "bigg", "Bigg", "bigl", "Bigl", "biggl", "Biggl", "bigm", "Bigm", "biggm",
    "Biggm", "bigr", "Bigr", "biggr", "Biggr",
];

/// Commands whose arguments are formulas: the name, the number of arguments,
/// and how often TeX typesets them, as measured with nested commands.
const COMMANDS: &[(&str, u8, u32)] = &[
    ("acute", 1, 1),
    ("bar", 1, 1),
    ("binom", 2, 1),
    ("boldsymbol", 1, 9),
    ("boxed", 1, 1),
    ("breve", 1, 1),
    ("cfrac", 2, 2),
    ("check", 1, 1),
    ("dbinom", 2, 1),
    ("ddddot", 1, 1),
    ("dddot", 1, 1),
    ("ddot", 1, 1),
    ("dfrac", 2, 2),
    ("dot", 1, 1),
    ("frac", 2, 1),
    ("grave", 1, 1),
    ("hat", 1, 1),
    ("hphantom", 1, 4),
    ("mathbb", 1, 1),
    ("mathbf", 1, 1),
    ("mathcal", 1, 1),
    ("mathfrak", 1, 1),
    ("mathit", 1, 1),
    ("mathnormal", 1, 1),
    ("mathring", 1, 1),
    ("mathrm", 1, 1),
    ("mathsf", 1, 1),
    ("mathtt", 1, 1),
    ("mod", 1, 1),
    ("overbrace", 1, 1),
    ("overleftarrow", 1, 4),
    ("overleftrightarrow", 1, 4),
    ("overline", 1, 1),
    ("overrightarrow", 1, 4),
    ("overset", 2, 3),
    ("phantom", 1, 4),
    ("pmod", 1, 1),
    ("pod", 1, 1),
    ("smash", 1, 4),
    ("stackrel", 2, 3),
    ("tbinom", 2, 1),
    ("tfrac", 2, 2),
    ("tilde", 1, 1),
    ("underbrace", 1, 1),
    ("underleftarrow", 1, 4),
    ("underleftrightarrow", 1, 4),
    ("underline", 1, 1),
    ("underrightarrow", 1, 4),
    ("underset", 2, 3),
    ("vec", 1, 1),
    ("vphantom", 1, 4),
    ("widehat", 1, 1),
    ("widetilde", 1, 1),
    ("xleftarrow", 1, 3),
    ("xrightarrow", 1, 3),
];

/// Commands whose argument is plain text.
const TEXT_COMMANDS: &[&str] = &[
    "mbox",
    "text",
    "textbf",
    "textit",
    "textnormal",
    "textrm",
    "textsf",
    "texttt",
];

/// Only here are `&` and `\\` allowed. `array` also has a column argument.
const ENVIRONMENTS: &[&str] = &[
    "aligned", "array", "bmatrix", "cases", "matrix", "pmatrix", "vmatrix",
];

/// Only use formulas with the reviewed bundled preamble. In particular, do
/// not interpret a document-supplied class, font/package name, language or
/// backend setting as template configuration. Prose fields may not contain
/// executable intermediates or even otherwise accepted formulas.
pub(super) fn reviewed_configuration(document: &Document, options: &FormatOptions) -> bool {
    let template = &options.template;
    if template.template.is_some()
        || template.data_dir.is_some()
        || std::env::var_os("PANDOC_DATA_DIRS").is_some_and(|dirs| !dirs.is_empty())
        || !template.in_header.is_empty()
        || !template.before_body.is_empty()
        || !template.after_body.is_empty()
        || template.language.is_some()
        || options.cite_method.is_some()
        || !template.variables.fields().keys().all(|name| {
            matches!(
                name.as_str(),
                "sourcefile" | "outputfile" | "curdir" | "pandoc-version" | "title-prefix"
            )
        })
        || !document
            .metadata
            .iter()
            .chain(template.metadata.iter().map(|(key, value)| (key, value)))
            .all(|(name, value)| prose_field(name, value))
    {
        return false;
    }
    // A lang attribute in the body can load Babel just like a template
    // variable. Keep local language switches out of this first subset.
    let changed_language = std::cell::Cell::new(false);
    let check_language = |attr: &Attr| {
        if attr.key_values.iter().any(|(name, _)| name == "lang") {
            changed_language.set(true);
        }
    };
    crate::xml_doc::walk_blocks(
        &document.blocks,
        &mut |block| {
            if let Block::Div(attr, _) | Block::Header(_, attr, _) = block {
                check_language(attr);
            }
        },
        &mut |inline| {
            if let Inline::Span(attr, _) = inline {
                check_language(attr);
            }
        },
    );
    !changed_language.get()
}

/// Whether a field is one whose text the template prints, and nothing else.
pub(super) fn prose_field(name: &str, value: &MetaValue) -> bool {
    if name == "lang" {
        // Babel makes no character active for these.
        return match value {
            MetaValue::String(language) => is_english(language),
            MetaValue::Inlines(inlines) => {
                matches!(inlines.as_slice(), [Inline::Str(language)] if is_english(language))
            }
            _ => false,
        };
    }
    matches!(
        name,
        "title"
            | "subtitle"
            | "author"
            | "date"
            | "abstract"
            | "keywords"
            | "description"
            | "subject"
    ) && plain_prose(value)
}

fn is_english(language: &str) -> bool {
    matches!(language, "en" | "en-GB" | "en-US")
}

fn text(inlines: &[Inline]) -> bool {
    inlines.iter().all(|inline| match inline {
        Inline::Str(_) | Inline::Space | Inline::SoftBreak | Inline::LineBreak => true,
        Inline::Emph(content)
        | Inline::Strong(content)
        | Inline::Superscript(content)
        | Inline::Subscript(content)
        | Inline::SmallCaps(content)
        | Inline::Quoted(_, content) => text(content),
        _ => false,
    })
}

fn plain_prose(value: &MetaValue) -> bool {
    match value {
        MetaValue::String(_) => true,
        MetaValue::Inlines(inlines) => text(inlines),
        MetaValue::List(values) => values.iter().all(plain_prose),
        MetaValue::Blocks(blocks) => blocks.iter().all(|block| match block {
            Block::Plain(inlines) | Block::Para(inlines) => text(inlines),
            _ => false,
        }),
        MetaValue::Bool(_) | MetaValue::Map(_) => false,
    }
}

/// The formula written anew, or what in it is not supported.
pub(super) fn serialized(source: &str) -> Result<String, String> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err("the formula is too long".to_owned());
    }
    let mut formula = Formula {
        rest: source,
        output: String::with_capacity(source.len() * 2),
        pieces: 0,
        repetitions: 1,
    };
    let end = formula.contents(0)?;
    if end != End::Source {
        return Err(end.unexpected());
    }
    if formula.output.trim().is_empty() {
        // Two dollar signs without anything between them start a display.
        return Ok("{}".to_owned());
    }
    Ok(formula.output)
}

/// What ends a part of a formula.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum End {
    Source,
    Brace,
    Middle,
    Right,
    Cell,
    Row,
    Environment,
}

impl End {
    fn unexpected(self) -> String {
        match self {
            Self::Source => "a brace, \\left or \\begin without its end",
            Self::Brace => "a closing brace without an opening one",
            Self::Middle => "\\middle that is not directly between \\left and \\right",
            Self::Right => "\\right without \\left",
            Self::Cell => "& outside of an environment",
            Self::Row => "\\\\ outside of an environment",
            Self::Environment => "\\end without \\begin",
        }
        .to_owned()
    }
}

struct Formula<'a> {
    rest: &'a str,
    output: String,
    pieces: u32,
    /// How often TeX typesets the part that is being read.
    repetitions: u32,
}

fn unsupported_command(name: &str) -> String {
    format!("\\{name} is not a supported command")
}

fn listed(list: &[&'static str], name: &str) -> Option<&'static str> {
    list.iter().find(|entry| **entry == name).copied()
}

fn is_plain_character(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || "+-=*/(),.<>[]|:;!?'".contains(ch)
}

/// Text is typeset like the prose of the document, so that letters of every
/// script may stand in it.
fn is_text_character(ch: char) -> bool {
    ch.is_alphanumeric() || " +-=*/(),.<>[]|:;!?'`\"@“”‘’–—…".contains(ch)
}

impl Formula<'_> {
    fn count_piece(&mut self) -> Result<(), String> {
        self.pieces = self.pieces.saturating_add(self.repetitions);
        if self.pieces > MAX_TYPESET_PIECES {
            return Err("the formula is too complex".to_owned());
        }
        Ok(())
    }

    fn repeated<T>(
        &mut self,
        times: u32,
        read: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let outer = self.repetitions;
        self.repetitions = outer.saturating_mul(times);
        let result = read(self);
        self.repetitions = outer;
        result
    }

    fn take(&mut self, prefix: &str) -> bool {
        match self.rest.strip_prefix(prefix) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    /// Whether there was a space.
    fn skip_spaces(&mut self) -> Result<bool, String> {
        let rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
        let spaces = &self.rest[..self.rest.len() - rest.len()];
        if spaces.matches('\n').count() > 1 {
            return Err("a blank line".to_owned());
        }
        self.rest = rest;
        Ok(!spaces.is_empty())
    }

    /// The name after a backslash: letters, or one other character.
    fn name(&mut self) -> Result<&str, String> {
        let end = self
            .rest
            .find(|ch: char| !ch.is_ascii_alphabetic())
            .unwrap_or(self.rest.len());
        let end = match (end, self.rest.chars().next()) {
            (_, None) => return Err("a backslash at the end".to_owned()),
            (0, Some(ch)) => ch.len_utf8(),
            _ => end,
        };
        let (name, rest) = self.rest.split_at(end);
        self.rest = rest;
        Ok(name)
    }

    /// Write a command without arguments. The space keeps it apart from a
    /// letter that follows.
    fn push_command(&mut self, name: &'static str) -> Result<(), String> {
        self.output.push('\\');
        self.output.push_str(name);
        if name.ends_with(|ch: char| ch.is_ascii_alphabetic()) {
            self.output.push(' ');
        }
        if name.ends_with(|ch: char| ch.is_ascii_alphabetic() || ch == ' ') {
            self.skip_spaces()?;
        }
        Ok(())
    }

    /// Read until something ends this part, and say what.
    fn contents(&mut self, depth: u8) -> Result<End, String> {
        if depth > MAX_GROUP_DEPTH {
            return Err("the formula is nested too deeply".to_owned());
        }
        loop {
            if self.skip_spaces()? {
                self.output.push(' ');
            }
            let Some(ch) = self.rest.chars().next() else {
                return Ok(End::Source);
            };
            self.count_piece()?;
            self.rest = &self.rest[ch.len_utf8()..];
            match ch {
                '}' => return Ok(End::Brace),
                '&' => return Ok(End::Cell),
                '{' => self.group(depth)?,
                '^' | '_' => {
                    self.output.push(ch);
                    self.script(depth)?;
                }
                '\\' => {
                    if let Some(end) = self.command(depth)? {
                        return Ok(end);
                    }
                }
                _ if is_plain_character(ch) => self.output.push(ch),
                _ => return Err(format!("the character {ch:?}")),
            }
        }
    }

    /// A group whose opening brace has been read.
    fn group(&mut self, depth: u8) -> Result<(), String> {
        self.output.push('{');
        self.expect(End::Brace, depth)?;
        self.output.push('}');
        Ok(())
    }

    fn expect(&mut self, expected: End, depth: u8) -> Result<(), String> {
        let end = self.contents(depth + 1)?;
        if end == expected {
            Ok(())
        } else {
            Err(end.unexpected())
        }
    }

    /// An argument: a group, or one character or symbol as TeX takes it. It is
    /// always written as a group.
    fn argument(&mut self, command: &str, depth: u8) -> Result<(), String> {
        self.skip_spaces()?;
        if self.take("{") {
            return self.group(depth);
        }
        let missing = || format!("{command} without an argument in braces");
        self.count_piece()?;
        self.output.push('{');
        if self.take("\\") {
            let name = self.name()?;
            let name = [RELATIONS, SYMBOLS, OPERATORS]
                .iter()
                .find_map(|list| listed(list, name))
                .ok_or_else(missing)?;
            self.push_command(name)?;
        } else {
            let ch = self
                .rest
                .chars()
                .next()
                .filter(|ch| ch.is_ascii_alphanumeric() || "+-*/=".contains(*ch))
                .ok_or_else(missing)?;
            self.rest = &self.rest[ch.len_utf8()..];
            self.output.push(ch);
        }
        self.output.push('}');
        Ok(())
    }

    /// A subscript or superscript. TeX also takes `x_\text{max}`.
    fn script(&mut self, depth: u8) -> Result<(), String> {
        self.skip_spaces()?;
        if let Some(rest) = self.rest.strip_prefix('\\') {
            let mut ahead = Formula {
                rest,
                output: String::new(),
                pieces: 0,
                repetitions: 1,
            };
            let name = ahead.name()?;
            if listed(TEXT_COMMANDS, name).is_some()
                || name == "operatorname"
                || COMMANDS.iter().any(|(command, ..)| *command == name)
            {
                if depth >= MAX_GROUP_DEPTH {
                    return Err("the formula is nested too deeply".to_owned());
                }
                self.rest = rest;
                self.output.push('{');
                self.command(depth + 1)?;
                self.output.push('}');
                return Ok(());
            }
        }
        self.argument("a subscript or superscript", depth)
    }

    /// A command whose backslash has been read. Some end the part they are in.
    fn command(&mut self, depth: u8) -> Result<Option<End>, String> {
        let name = self.name()?.to_owned();
        let name = name.as_str();
        if let Some(name) = [RELATIONS, SYMBOLS, CONTROL_SYMBOLS]
            .iter()
            .find_map(|list| listed(list, name))
        {
            self.push_command(name)?;
        } else if let Some(name) = listed(OPERATORS, name) {
            self.push_command(name)?;
            self.limits()?;
        } else if let Some(&(name, arguments, repetitions)) =
            COMMANDS.iter().find(|(command, ..)| *command == name)
        {
            self.output.push('\\');
            self.output.push_str(name);
            self.repeated(repetitions, |formula| {
                (0..arguments).try_for_each(|_| formula.argument(&format!("\\{name}"), depth))
            })?;
        } else if let Some(name) = listed(TEXT_COMMANDS, name) {
            self.text(name)?;
        } else if let Some(name) = listed(DELIMITER_SIZES, name) {
            self.output.push('\\');
            self.output.push_str(name);
            self.delimiter(name)?;
        } else {
            match name {
                "\\" => return Ok(Some(End::Row)),
                "middle" => return Ok(Some(End::Middle)),
                "right" => return Ok(Some(End::Right)),
                "end" => return Ok(Some(End::Environment)),
                "begin" => self.environment(depth)?,
                "left" => self.fence(depth)?,
                "not" => self.negation()?,
                "operatorname" => {
                    self.output.push_str("\\operatorname");
                    if self.take("*") {
                        self.output.push('*');
                    }
                    self.argument("\\operatorname", depth)?;
                    self.limits()?;
                }
                "sqrt" => {
                    self.output.push_str("\\sqrt");
                    self.skip_spaces()?;
                    if self.take("[") {
                        self.root_index(depth)?;
                    }
                    self.argument("\\sqrt", depth)?;
                }
                "limits" | "nolimits" => {
                    return Err(format!("\\{name} without an operator before it"));
                }
                _ => return Err(unsupported_command(name)),
            }
        }
        Ok(None)
    }

    fn limits(&mut self) -> Result<(), String> {
        for name in ["limits", "nolimits"] {
            let rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
            if let Some(rest) = rest
                .strip_prefix('\\')
                .and_then(|rest| rest.strip_prefix(name))
                && !rest.starts_with(|ch: char| ch.is_ascii_alphabetic())
            {
                self.rest = rest;
                return self.push_command(name);
            }
        }
        Ok(())
    }

    /// The index of a root, whose opening bracket has been read. It is written
    /// in braces, so that no bracket in it can end it.
    fn root_index(&mut self, depth: u8) -> Result<(), String> {
        let missing = || "\\sqrt with an index that is not simple".to_owned();
        let end = self.rest.find(']').ok_or_else(missing)?;
        let (index, rest) = self.rest.split_at(end);
        let index = index
            .strip_prefix('{')
            .and_then(|index| index.strip_suffix('}'))
            .unwrap_or(index);
        self.rest = index;
        self.output.push_str("[{");
        let end = self.repeated(4, |formula| formula.contents(depth + 1))?;
        if end != End::Source {
            return Err(missing());
        }
        self.output.push_str("}]");
        self.rest = &rest[1..];
        Ok(())
    }

    fn negation(&mut self) -> Result<(), String> {
        self.output.push_str("\\not");
        self.skip_spaces()?;
        for relation in ["=", "<", ">"] {
            if self.take(relation) {
                self.output.push_str(relation);
                return Ok(());
            }
        }
        let missing = || "\\not without a relation after it".to_owned();
        if !self.take("\\") {
            return Err(missing());
        }
        let name = listed(RELATIONS, self.name()?).ok_or_else(missing)?;
        self.push_command(name)
    }

    fn delimiter(&mut self, command: &str) -> Result<(), String> {
        self.skip_spaces()?;
        for delimiter in DELIMITER_CHARACTERS {
            if self.take(delimiter) {
                self.output.push_str(delimiter);
                return Ok(());
            }
        }
        let missing = || format!("\\{command} without a supported delimiter");
        if !self.take("\\") {
            return Err(missing());
        }
        let name = self.name()?;
        let name = listed(&["{", "}", "|"], name)
            .or_else(|| listed(DELIMITERS, name))
            .ok_or_else(missing)?;
        self.push_command(name)
    }

    /// `\left`, a formula and `\right`, perhaps with `\middle` between them.
    fn fence(&mut self, depth: u8) -> Result<(), String> {
        self.output.push_str("\\left");
        self.delimiter("left")?;
        loop {
            match self.contents(depth + 1)? {
                End::Middle => {
                    self.output.push_str("\\middle");
                    self.delimiter("middle")?;
                }
                End::Right => break,
                end => return Err(end.unexpected()),
            }
        }
        self.output.push_str("\\right");
        self.delimiter("right")
    }

    fn text(&mut self, command: &'static str) -> Result<(), String> {
        self.skip_spaces()?;
        if !self.take("{") {
            return Err(format!("\\{command} without an argument in braces"));
        }
        self.output.push('\\');
        self.output.push_str(command);
        self.output.push('{');
        loop {
            if self.skip_spaces()? {
                self.output.push(' ');
            }
            self.count_piece()?;
            let Some(ch) = self.rest.chars().next() else {
                return Err(End::Source.unexpected());
            };
            self.rest = &self.rest[ch.len_utf8()..];
            match ch {
                '}' => {
                    self.output.push('}');
                    return Ok(());
                }
                '\\' => {
                    let name = self.name()?;
                    let name = listed(&["{", "}", "%", "&", "#", "_", "$", " "], name)
                        .ok_or_else(|| format!("\\{name} in the text of \\{command}"))?;
                    self.push_command(name)?;
                }
                _ if is_text_character(ch) => self.output.push(ch),
                _ => return Err(format!("the character {ch:?} in the text of \\{command}")),
            }
        }
    }

    /// The name of an environment in braces.
    fn environment_name(&mut self) -> Result<&'static str, String> {
        self.skip_spaces()?;
        let name = self
            .rest
            .strip_prefix('{')
            .and_then(|rest| rest.split_once('}'));
        let Some((name, rest)) = name else {
            return Err("\\begin or \\end without a name".to_owned());
        };
        let environment = listed(ENVIRONMENTS, name)
            .ok_or_else(|| format!("{name} is not a supported environment"))?;
        self.rest = rest;
        Ok(environment)
    }

    /// An environment whose `\begin` has been read.
    fn environment(&mut self, depth: u8) -> Result<(), String> {
        let name = self.environment_name()?;
        self.output.push_str("\\begin{");
        self.output.push_str(name);
        self.output.push('}');
        if name == "array" {
            self.array_columns()?;
        }
        // TeX typesets `aligned` once to measure it.
        let repetitions = if name == "aligned" { 2 } else { 1 };
        self.repeated(repetitions, |formula| formula.rows(depth))?;
        if self.environment_name()? != name {
            return Err(format!("\\begin{{{name}}} with another \\end"));
        }
        self.output.push_str("\\end{");
        self.output.push_str(name);
        self.output.push('}');
        Ok(())
    }

    fn array_columns(&mut self) -> Result<(), String> {
        self.skip_spaces()?;
        let columns = self
            .rest
            .strip_prefix('{')
            .and_then(|rest| rest.split_once('}'));
        let Some((columns, rest)) = columns else {
            return Err("array without columns".to_owned());
        };
        self.output.push('{');
        let mut count = 0;
        for column in columns.chars().filter(|ch| *ch != ' ') {
            if !matches!(column, 'l' | 'c' | 'r' | '|') || count == MAX_ARRAY_COLUMNS {
                return Err("array with columns other than l, c, r and |".to_owned());
            }
            count += 1;
            self.output.push(column);
        }
        self.output.push('}');
        self.rest = rest;
        Ok(())
    }

    fn rows(&mut self, depth: u8) -> Result<(), String> {
        self.row_start()?;
        loop {
            match self.contents(depth + 1)? {
                End::Cell => {
                    self.output.push_str("& ");
                    self.skip_spaces()?;
                }
                End::Row => {
                    self.output.push_str("\\\\ ");
                    self.row_start()?;
                }
                End::Environment => return Ok(()),
                end => return Err(end.unexpected()),
            }
        }
    }

    /// `\\` and `\begin` would take a bracket or a star for an argument.
    fn row_start(&mut self) -> Result<(), String> {
        self.skip_spaces()?;
        if self.rest.starts_with(['[', '*']) {
            return Err("[ or * at the start of a row".to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_are_written_anew() {
        for (source, expected) in [
            ("d = n / a", "d = n / a"),
            ("", "{}"),
            (" ", "{}"),
            (r"\alpha \le\beta", r"\alpha \le \beta "),
            (r"\alpha^2x", r"\alpha ^{2}x"),
            (r"\frac12", r"\frac{1}{2}"),
            (r"\sqrt [3] {8}", r"\sqrt[{3}]{8}"),
            (r"\hat\theta + \mathbb R", r"\hat{\theta }+ \mathbb{R}"),
            (r"x_\text{max}^\alpha", r"x_{\text{max}}^{\alpha }"),
            (r"\int\limits_0^1 x\,dx", r"\int \limits _{0}^{1} x\,dx"),
            (r"\operatorname*{argmax}_x", r"\operatorname*{argmax}_{x}"),
            (r"\text{ 5\%  für  } x", r"\text{ 5\% für } x"),
            (
                r"\left( a \middle| b \right\}",
                r"\left( a \middle| b \right\}",
            ),
            (r"a \not\in b \not= c", r"a \not\in b \not= c"),
            (
                "\\begin{array} {c|r} a&b\\\\\n c & d \\end{array}",
                r"\begin{array}{c|r}a& b\\ c & d \end{array}",
            ),
        ] {
            assert_eq!(serialized(source).as_deref(), Ok(expected), "{source:?}");
            assert_eq!(serialized(expected).as_deref(), Ok(expected));
        }
    }

    #[test]
    fn constructs_outside_the_grammar_are_named() {
        for (source, problem) in [
            (r"\unknown{x}", r"\unknown is not a supported command"),
            (r"\input{private-file}", r"\input is not"),
            (r"\alphaFoo", r"\alphaFoo is not"),
            (r"\cancel{x}", r"\cancel is not"),
            (r"x \) y", r"\) is not"),
            (r"x \] y", r"\] is not"),
            (r"\text{\input{x}}", r"\input in the text of \text"),
            (r"\mbox{$x$}", r"the character '$' in the text of \mbox"),
            (
                r"\begin{align}x\end{align}",
                "align is not a supported environment",
            ),
            (
                r"\begin{document}x\end{document}",
                "document is not a supported",
            ),
            (r"\begin{array}{p{1cm}}x\end{array}", "array with columns"),
            (r"\begin{array}{@{}c}x\end{array}", "array with columns"),
            (r"\begin{array}x\end{array}", "array without columns"),
            (
                r"\begin{matrix}x\end{pmatrix}",
                r"\begin{matrix} with another \end",
            ),
            (
                r"\begin{matrix}a \\[2pt] b\end{matrix}",
                "[ or * at the start of a row",
            ),
            (
                r"\begin{matrix}a \\* b\end{matrix}",
                "[ or * at the start of a row",
            ),
            (
                r"\begin{aligned}[t]a\end{aligned}",
                "[ or * at the start of a row",
            ),
            (r"\frac{1}", r"\frac without an argument"),
            (r"\hat\mathbf{x}", r"\hat without an argument"),
            (r"\sqrt[x", r"\sqrt with an index"),
            (r"\left x", r"\left without a supported delimiter"),
            (r"\left( x", "without its end"),
            (r"\right)", r"\right without \left"),
            (r"{\left( x} \right)", "closing brace"),
            (r"\left( {\middle| x} \right)", r"\middle that is not"),
            (r"x \limits_0", r"\limits without an operator"),
            (r"\not x", r"\not without a relation"),
            ("{x", "without its end"),
            ("x}", "closing brace"),
            ("x_", "a subscript or superscript without"),
            ("x^^2", "a subscript or superscript without"),
            ("x^^5cinput", "a subscript or superscript without"),
            ("x & y", "& outside"),
            (r"x \\ y", r"\\ outside"),
            (r"\begin{matrix}{a & b}\end{matrix}", "& outside"),
            (r"\begin{matrix}\frac{a \\ b}{c}\end{matrix}", r"\\ outside"),
            ("x $ y", "the character '$'"),
            ("x % note", "the character '%'"),
            ("x # y", "the character '#'"),
            ("x ~ y", "the character '~'"),
            ("x\n\ny", "a blank line"),
            ("café", "the character 'é'"),
            ("x\\", "a backslash at the end"),
        ] {
            let error = serialized(source).expect_err(source);
            assert!(error.contains(problem), "{source:?}: {error}");
        }
    }

    #[test]
    fn depth_size_and_repeated_typesetting_are_bounded() {
        let nested = |open: &str, close: &str, depth| {
            serialized(&format!("{}x{}", open.repeat(depth), close.repeat(depth)))
        };
        for (open, close) in [
            ("{", "}"),
            (r"\sqrt{", "}"),
            (r"x^\mathrm{", "}"),
            (r"\left(", r"\right)"),
            (r"\begin{matrix}", r"\end{matrix}"),
        ] {
            assert!(nested(open, close, 16).is_ok(), "{open}");
            assert!(nested(open, close, 33).is_err(), "{open}");
            assert!(nested(open, close, 5000).is_err(), "{open}");
        }
        for (open, close) in [
            (r"\boldsymbol{", "}"),
            (r"\overset{y}{", "}"),
            (r"\begin{aligned}", r"\end{aligned}"),
        ] {
            assert!(nested(open, close, 4).is_ok(), "{open}");
            assert!(
                nested(open, close, 20).unwrap_err().contains("too complex"),
                "{open}"
            );
        }
        assert!(serialized(&"x".repeat(MAX_SOURCE_BYTES + 1)).is_err());
    }

    /// Check a formula that the serializer wrote without its own parser: every
    /// control sequence is known, nothing else is special to TeX and the
    /// braces are balanced.
    fn check_output(output: &str) {
        const STRUCTURE: &[&str] = &[
            "\\",
            "begin",
            "end",
            "left",
            "limits",
            "middle",
            "nolimits",
            "not",
            "operatorname",
            "right",
            "sqrt",
        ];
        let is_known = |name: &str| {
            [
                RELATIONS,
                SYMBOLS,
                OPERATORS,
                CONTROL_SYMBOLS,
                DELIMITERS,
                DELIMITER_SIZES,
                TEXT_COMMANDS,
                STRUCTURE,
            ]
            .iter()
            .any(|list| list.contains(&name))
                || COMMANDS.iter().any(|(command, ..)| *command == name)
        };
        let mut braces = 0;
        let mut environments = Vec::new();
        let mut rest = output;
        while let Some(ch) = rest.chars().next() {
            rest = &rest[ch.len_utf8()..];
            match ch {
                '\\' => {
                    let letters = rest
                        .find(|ch: char| !ch.is_ascii_alphabetic())
                        .unwrap_or(rest.len());
                    let end = letters.max(1);
                    let name = &rest[..end];
                    assert!(is_known(name), "\\{name} in {output:?}");
                    rest = &rest[end..];
                    if matches!(name, "begin" | "end") {
                        let (environment, _) = rest[1..].split_once('}').unwrap();
                        assert!(ENVIRONMENTS.contains(&environment), "{output:?}");
                        if name == "begin" {
                            environments.push(environment);
                        } else {
                            assert_eq!(environments.pop(), Some(environment), "{output:?}");
                        }
                    }
                    if name == "\\" {
                        assert!(!rest.trim_start().starts_with(['[', '*']), "{output:?}");
                    }
                }
                '{' => braces += 1,
                '}' => {
                    braces -= 1;
                    assert!(braces >= 0, "{output:?}");
                }
                '^' | '_' => assert!(rest.starts_with('{'), "{output:?}"),
                '&' => assert!(!environments.is_empty(), "{output:?}"),
                _ => assert!(
                    !"$%#~\n\r\t".contains(ch) && !ch.is_control(),
                    "{ch:?} in {output:?}"
                ),
            }
        }
        assert_eq!(braces, 0, "{output:?}");
        assert!(environments.is_empty(), "{output:?}");
        assert_eq!(serialized(output).as_deref(), Ok(output));
    }

    #[test]
    fn the_tables_hold_no_command_that_acts() {
        let forbidden = [
            "begingroup",
            "catcode",
            "char",
            "closeout",
            "csname",
            "def",
            "directlua",
            "edef",
            "endcsname",
            "endgroup",
            "ensuremath",
            "everymath",
            "expandafter",
            "gdef",
            "hbox",
            "href",
            "immediate",
            "include",
            "includegraphics",
            "input",
            "jobname",
            "label",
            "let",
            "loop",
            "lowercase",
            "newcommand",
            "openin",
            "openout",
            "par",
            "read",
            "ref",
            "renewcommand",
            "scantokens",
            "special",
            "string",
            "tag",
            "the",
            "uppercase",
            "url",
            "verb",
            "write",
        ];
        for name in forbidden {
            for source in [
                format!(r"\{name}"),
                format!(r"\{name}{{x}}"),
                format!(r"\{name} x"),
                format!(r"x^\{name}"),
                format!(r"\frac{{\{name}}}{{x}}"),
                format!(r"\hat\{name}"),
                format!(r"\text{{\{name}}}"),
                format!(r"\left\{name}"),
                format!(r"\big\{name}"),
                format!(r"\not\{name}"),
                format!(r"\sqrt[\{name}]{{x}}"),
                format!(r"\begin{{matrix}}\{name}&x\end{{matrix}}"),
                format!(r"\begin{{{name}}}x\end{{{name}}}"),
            ] {
                assert!(serialized(&source).is_err(), "{source}");
            }
        }
    }

    /// A small generator with a fixed seed, so that failures repeat.
    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % limit as u64) as usize
        }

        fn pick<'a>(&mut self, list: &[&'a str]) -> &'a str {
            list[self.below(list.len())]
        }

        fn formula(&mut self, depth: usize) -> String {
            let mut formula = String::new();
            for _ in 0..=self.below(4) {
                let inner = |random: &mut Self| {
                    if depth == 0 {
                        "x".to_owned()
                    } else {
                        random.formula(depth - 1)
                    }
                };
                match self.below(12) {
                    0 => formula += &format!("\\{} ", self.pick(SYMBOLS)),
                    1 => formula += &format!("\\{}", self.pick(CONTROL_SYMBOLS)),
                    2 => formula += &format!("\\{}\\limits", self.pick(OPERATORS)),
                    3 => {
                        let (name, arguments, _) = COMMANDS[self.below(COMMANDS.len())];
                        formula += &format!("\\{name}");
                        for _ in 0..arguments {
                            formula += &format!("{{{}}}", inner(self));
                        }
                    }
                    4 => formula += &format!("_{{{}}}^ 2", inner(self)),
                    5 => {
                        formula +=
                            &format!("\\left\\{}{}\\right.", self.pick(DELIMITERS), inner(self));
                    }
                    6 => {
                        let name = self.pick(ENVIRONMENTS);
                        let columns = if name == "array" { "{l|r}" } else { "" };
                        formula += &format!(
                            "\\begin{{{name}}}{columns}{} & {}\\\\ {}\\end{{{name}}}",
                            inner(self),
                            inner(self),
                            inner(self)
                        );
                    }
                    7 => formula += &format!("\\{}{{a \\% ß}}", self.pick(TEXT_COMMANDS)),
                    8 => formula += &format!("\\not\\{} ", self.pick(RELATIONS)),
                    9 => formula += &format!("\\sqrt[3]{{{}}}", inner(self)),
                    10 => formula += &format!("\\{}|", self.pick(DELIMITER_SIZES)),
                    _ => formula += self.pick(&["x", " ", "+", "'", "[", "*", ",", "1", "\n"]),
                }
            }
            formula
        }
    }

    #[test]
    fn no_output_holds_a_control_sequence_outside_the_tables() {
        const HOSTILE: &[&str] = &[
            "\\",
            "\\\\",
            "{",
            "}",
            "[",
            "]",
            "$",
            "$$",
            "%",
            "#1",
            "~",
            "^^",
            "^^5c",
            "&",
            "_",
            "^",
            "*",
            "\n",
            "\n\n",
            "\0",
            "\t",
            "\u{a0}",
            "\u{202e}",
            "é",
            "\\)",
            "\\]",
            "\\(",
            "\\input",
            "input{x}",
            "\\def\\x{y}",
            "\\csname",
            "\\write18{id}",
            "\\begin{",
            "\\end{",
            "\\end{matrix}",
            "\\begin{matrix}",
            "matrix}",
            "\\left",
            "\\right",
            "\\middle",
            "\\text{",
            "\\mbox{$",
            "\\limits",
            "\\not",
            "\\sqrt[",
            "\\operatorname*",
            "\\hat",
            "\\big",
            "\\ ",
            "x",
            "\\alpha",
        ];
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        let mut accepted = [0, 0];
        for round in 0..12_000 {
            let is_damaged = round % 3 != 0;
            let mut source = random.formula(3);
            if is_damaged {
                for _ in 0..=random.below(3) {
                    let boundaries: Vec<usize> = source
                        .char_indices()
                        .map(|(at, _)| at)
                        .chain([source.len()])
                        .collect();
                    let at = boundaries[random.below(boundaries.len())];
                    let to = boundaries[random.below(boundaries.len())];
                    if random.below(3) == 0 {
                        source.replace_range(at.min(to)..at.max(to), "");
                    } else {
                        source.insert_str(at, random.pick(HOSTILE));
                    }
                }
            }
            if let Ok(output) = serialized(&source) {
                accepted[usize::from(is_damaged)] += 1;
                check_output(&output);
            }
        }
        // The check would be empty if the grammar refused nearly all of them.
        assert!(accepted[0] > 2_000 && accepted[1] > 200, "{accepted:?}");
    }

    #[test]
    fn every_corpus_formula_is_supported() {
        let corpus = crate::json::decode(include_bytes!(
            "../../tests/compat/pdf/writer/formula-corpus.json"
        ))
        .unwrap();
        let mut count = 0;
        crate::writer::walk_document_inlines(&corpus, &mut |event| {
            if let crate::writer::InlineEvent::Math(_, source) = event {
                count += 1;
                check_output(&serialized(source)?);
            }
            Ok::<(), String>(())
        })
        .unwrap();
        assert!(count >= 150, "{count}");
    }
}
