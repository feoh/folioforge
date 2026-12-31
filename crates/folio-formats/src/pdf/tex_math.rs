//! Parse formulas with a small, closed grammar and write them anew. This is
//! not a TeX sanitizer: what the engine gets is composed of the names in the
//! tables below, of checked characters and of braces that are balanced by
//! construction. The source of a formula is never passed on.
//!
//! No token may end the surrounding math, start a comment, define, expand or
//! read anything, or scan arguments beyond its own. Every name is defined by
//! the packages that the default LaTeX template loads. The executable,
//! command-line options, templates and includes remain trusted.

use crate::latex::{escape::babel_name, variables::is_loaded_on_demand};
use folio_core::model::{Inline, MathType, MetaValue};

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

/// What ConTeXt may get: the commands that it defines with the meaning they
/// have in LaTeX, as each was tried in ConTeXt 2023.05.05. It ends with an
/// error at a command that it does not define, such as `\begin`, `\tag` or
/// `\operatorname`. Left out are also `\Cap`, which is for text there,
/// symbols that its font does not have (`\backprime`, `\bigstar`, `\digamma`,
/// `\pitchfork`, `\subseteqq`, `\supseteqq`) and those that it turns round
/// (`\circlearrowleft`, `\ntriangleleft` and their counterparts).
const CONTEXT_COMMANDS: &[&str] = &[
    " ",
    "!",
    "#",
    "$",
    "%",
    "&",
    ",",
    ";",
    ">",
    "Big",
    "Bigg",
    "Biggl",
    "Biggm",
    "Biggr",
    "Bigl",
    "Bigm",
    "Bigr",
    "Box",
    "Bumpeq",
    "Cup",
    "Delta",
    "Downarrow",
    "Gamma",
    "Im",
    "Lambda",
    "Leftarrow",
    "Leftrightarrow",
    "Lleftarrow",
    "Longleftarrow",
    "Longleftrightarrow",
    "Longrightarrow",
    "Lsh",
    "Omega",
    "Phi",
    "Pi",
    "Pr",
    "Psi",
    "Re",
    "Rightarrow",
    "Rrightarrow",
    "Rsh",
    "Sigma",
    "Subset",
    "Supset",
    "Theta",
    "Uparrow",
    "Updownarrow",
    "Upsilon",
    "Vdash",
    "Vert",
    "Vvdash",
    "Xi",
    "_",
    "acute",
    "aleph",
    "alpha",
    "amalg",
    "angle",
    "approx",
    "approxeq",
    "arccos",
    "arcsin",
    "arctan",
    "arg",
    "ast",
    "asymp",
    "backsim",
    "backslash",
    "bar",
    "barwedge",
    "because",
    "beta",
    "beth",
    "between",
    "big",
    "bigcap",
    "bigcirc",
    "bigcup",
    "bigg",
    "biggl",
    "biggm",
    "biggr",
    "bigl",
    "bigm",
    "bigodot",
    "bigoplus",
    "bigotimes",
    "bigr",
    "bigsqcup",
    "bigtriangledown",
    "bigtriangleup",
    "biguplus",
    "bigvee",
    "bigwedge",
    "binom",
    "blacklozenge",
    "blacksquare",
    "blacktriangle",
    "blacktriangledown",
    "bmod",
    "boldsymbol",
    "bot",
    "bowtie",
    "boxdot",
    "boxed",
    "boxminus",
    "boxplus",
    "boxtimes",
    "breve",
    "bullet",
    "cap",
    "cdot",
    "cdotp",
    "cdots",
    "centerdot",
    "cfrac",
    "check",
    "checkmark",
    "chi",
    "circ",
    "circeq",
    "circledast",
    "circledcirc",
    "circleddash",
    "clubsuit",
    "colon",
    "complement",
    "cong",
    "coprod",
    "cos",
    "cosh",
    "cot",
    "coth",
    "csc",
    "cup",
    "curlyvee",
    "curlywedge",
    "curvearrowleft",
    "curvearrowright",
    "dag",
    "dagger",
    "daleth",
    "dashv",
    "dbinom",
    "ddag",
    "ddagger",
    "ddddot",
    "dddot",
    "ddot",
    "ddots",
    "deg",
    "delta",
    "det",
    "dfrac",
    "diamond",
    "diamondsuit",
    "dim",
    "displaystyle",
    "div",
    "divideontimes",
    "dot",
    "doteq",
    "doteqdot",
    "dotplus",
    "dots",
    "downarrow",
    "downdownarrows",
    "downharpoonleft",
    "downharpoonright",
    "ell",
    "emptyset",
    "enspace",
    "epsilon",
    "eqcirc",
    "equiv",
    "eta",
    "eth",
    "exists",
    "exp",
    "flat",
    "forall",
    "frac",
    "frown",
    "gamma",
    "gcd",
    "ge",
    "geq",
    "geqq",
    "geqslant",
    "gets",
    "gg",
    "ggg",
    "gimel",
    "gneqq",
    "gnsim",
    "grave",
    "gtrapprox",
    "gtrless",
    "gtrsim",
    "hat",
    "hbar",
    "heartsuit",
    "hom",
    "hookleftarrow",
    "hookrightarrow",
    "hphantom",
    "hslash",
    "iff",
    "iiiint",
    "iiint",
    "iint",
    "imath",
    "impliedby",
    "implies",
    "in",
    "inf",
    "infty",
    "injlim",
    "int",
    "intercal",
    "iota",
    "jmath",
    "kappa",
    "ker",
    "lVert",
    "lambda",
    "land",
    "langle",
    "lbrace",
    "lbrack",
    "lceil",
    "ldots",
    "le",
    "leadsto",
    "left",
    "leftarrow",
    "leftarrowtail",
    "leftharpoondown",
    "leftharpoonup",
    "leftleftarrows",
    "leftrightarrow",
    "leftrightarrows",
    "leftrightharpoons",
    "leftrightsquigarrow",
    "leftthreetimes",
    "leq",
    "leqq",
    "leqslant",
    "lessapprox",
    "lessgtr",
    "lesssim",
    "lfloor",
    "lg",
    "lim",
    "liminf",
    "limits",
    "limsup",
    "ll",
    "llcorner",
    "lll",
    "ln",
    "lneq",
    "lneqq",
    "lnot",
    "lnsim",
    "log",
    "longleftarrow",
    "longleftrightarrow",
    "longmapsto",
    "longrightarrow",
    "looparrowleft",
    "looparrowright",
    "lor",
    "lozenge",
    "lrcorner",
    "ltimes",
    "lvert",
    "maltese",
    "mapsto",
    "mathbb",
    "mathbf",
    "mathbin",
    "mathcal",
    "mathfrak",
    "mathit",
    "mathop",
    "mathord",
    "mathrel",
    "mathring",
    "mathrm",
    "mathtt",
    "max",
    "mbox",
    "measuredangle",
    "medspace",
    "mho",
    "mid",
    "middle",
    "min",
    "mod",
    "models",
    "mp",
    "mu",
    "multimap",
    "nLeftarrow",
    "nLeftrightarrow",
    "nRightarrow",
    "nabla",
    "natural",
    "ncong",
    "ne",
    "nearrow",
    "neg",
    "negmedspace",
    "negthickspace",
    "negthinspace",
    "neq",
    "nexists",
    "ngeq",
    "ngtr",
    "ni",
    "nleftarrow",
    "nleftrightarrow",
    "nleq",
    "nless",
    "nmid",
    "nolimits",
    "not",
    "notin",
    "nparallel",
    "nprec",
    "nrightarrow",
    "nsim",
    "nsubseteq",
    "nsucc",
    "nsupseteq",
    "nu",
    "nvDash",
    "nvdash",
    "nwarrow",
    "odot",
    "oint",
    "omega",
    "ominus",
    "oplus",
    "oslash",
    "otimes",
    "overbrace",
    "overleftarrow",
    "overleftrightarrow",
    "overline",
    "overrightarrow",
    "overset",
    "owns",
    "parallel",
    "partial",
    "perp",
    "phantom",
    "phi",
    "pi",
    "pm",
    "pmod",
    "prec",
    "preccurlyeq",
    "preceq",
    "precsim",
    "prime",
    "prod",
    "projlim",
    "propto",
    "psi",
    "qquad",
    "quad",
    "rVert",
    "rangle",
    "rbrace",
    "rbrack",
    "rceil",
    "restriction",
    "rfloor",
    "rho",
    "right",
    "rightarrow",
    "rightarrowtail",
    "rightharpoondown",
    "rightharpoonup",
    "rightleftarrows",
    "rightleftharpoons",
    "rightrightarrows",
    "rightsquigarrow",
    "rightthreetimes",
    "rtimes",
    "rvert",
    "scriptscriptstyle",
    "scriptstyle",
    "searrow",
    "sec",
    "setminus",
    "sharp",
    "sigma",
    "sim",
    "simeq",
    "sin",
    "sinh",
    "smash",
    "smile",
    "spadesuit",
    "sphericalangle",
    "sqcap",
    "sqcup",
    "sqrt",
    "sqsubset",
    "sqsubseteq",
    "sqsupset",
    "sqsupseteq",
    "square",
    "stackrel",
    "star",
    "subset",
    "subseteq",
    "subsetneq",
    "succ",
    "succcurlyeq",
    "succeq",
    "succsim",
    "sum",
    "sup",
    "supset",
    "supseteq",
    "supsetneq",
    "surd",
    "swarrow",
    "tan",
    "tanh",
    "tau",
    "tbinom",
    "text",
    "textstyle",
    "tfrac",
    "therefore",
    "theta",
    "thickspace",
    "thinspace",
    "tilde",
    "times",
    "to",
    "top",
    "triangle",
    "triangledown",
    "triangleleft",
    "triangleq",
    "triangleright",
    "twoheadleftarrow",
    "twoheadrightarrow",
    "ulcorner",
    "underbrace",
    "underleftarrow",
    "underleftrightarrow",
    "underline",
    "underrightarrow",
    "underset",
    "uparrow",
    "updownarrow",
    "upharpoonleft",
    "upharpoonright",
    "uplus",
    "upsilon",
    "upuparrows",
    "urcorner",
    "vDash",
    "varTheta",
    "varepsilon",
    "varkappa",
    "varnothing",
    "varphi",
    "varpi",
    "varrho",
    "varsigma",
    "vartheta",
    "vdash",
    "vdots",
    "vec",
    "vee",
    "veebar",
    "vert",
    "vphantom",
    "wedge",
    "widehat",
    "widetilde",
    "wp",
    "wr",
    "xi",
    "xleftarrow",
    "xrightarrow",
    "zeta",
    "{",
    "|",
    "}",
];

/// Operators that take a bracket after them for options in ConTeXt.
const CONTEXT_OPERATORS_WITH_OPTIONS: &[&str] = &[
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
    "iiiint",
    "iiint",
    "iint",
    "int",
    "oint",
    "prod",
    "sum",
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
    ("bcancel", 1, 4),
    ("binom", 2, 1),
    ("boldsymbol", 1, 9),
    ("boxed", 1, 1),
    ("breve", 1, 1),
    ("cancel", 1, 4),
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
    ("mathbin", 1, 1),
    ("mathbf", 1, 1),
    ("mathcal", 1, 1),
    ("mathfrak", 1, 1),
    ("mathit", 1, 1),
    ("mathnormal", 1, 1),
    ("mathop", 1, 1),
    ("mathord", 1, 1),
    ("mathrel", 1, 1),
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
    ("widehat", 1, 4),
    ("widetilde", 1, 4),
    ("xcancel", 1, 4),
    ("xleftarrow", 1, 3),
    ("xrightarrow", 1, 3),
];

/// Commands whose argument is plain text, perhaps with formulas in it.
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

/// How often TeX typesets the text of the commands above: `\text` prepares it
/// for all four sizes.
const TEXT_REPETITIONS: u32 = 4;

/// Parts of a formula. `&` and `\\` are allowed only in these and in
/// `DISPLAY_ENVIRONMENTS`. `array` and `alignedat` also have an argument.
const ENVIRONMENTS: &[&str] = &[
    "Bmatrix",
    "Vmatrix",
    "aligned",
    "alignedat",
    "array",
    "bmatrix",
    "cases",
    "gathered",
    "matrix",
    "pmatrix",
    "smallmatrix",
    "split",
    "vmatrix",
];

/// Environments that are a formula of their own. The LaTeX writer copies a
/// displayed formula that starts with one, without delimiters around it.
const DISPLAY_ENVIRONMENTS: &[&str] = &[
    "align",
    "align*",
    "alignat",
    "alignat*",
    "displaymath",
    "eqnarray",
    "eqnarray*",
    "equation",
    "equation*",
    "flalign",
    "flalign*",
    "gather",
    "gather*",
    "multline",
    "multline*",
];

/// Classes and packages of fonts that leave the characters and commands of the
/// tables above their meaning. A document may name any installed one, and some
/// change it: `ltxdoc` makes `|` start verbatim text, for example.
const DOCUMENT_CLASSES: &[&str] = &[
    "IEEEtran",
    "acmart",
    "amsart",
    "amsbook",
    "amsproc",
    "article",
    "book",
    "ctexart",
    "ctexbook",
    "ctexrep",
    "elsarticle",
    "extarticle",
    "extbook",
    "extreport",
    "letter",
    "llncs",
    "memoir",
    "report",
    "revtex4-1",
    "revtex4-2",
    "scrartcl",
    "scrbook",
    "scrreprt",
    "tufte-book",
    "tufte-handout",
];
/// Options of classes. `babel` reads them too and would load a language that
/// is among them.
const CLASS_OPTIONS: &[&str] = &[
    "c",
    "draft",
    "final",
    "fleqn",
    "handout",
    "landscape",
    "leqno",
    "notitlepage",
    "onecolumn",
    "oneside",
    "openany",
    "openbib",
    "openright",
    "portrait",
    "t",
    "titlepage",
    "twocolumn",
    "twoside",
];
/// Settings of the KOMA classes and of beamer.
const CLASS_KEYS: &[&str] = &[
    "BCOR",
    "DIV",
    "aspectratio",
    "bibliography",
    "captions",
    "chapterprefix",
    "fontsize",
    "footnotes",
    "headings",
    "headsepline",
    "listof",
    "numbers",
    "open",
    "paper",
    "parskip",
    "titlepage",
    "toc",
    "twocolumn",
    "twoside",
];
/// The definitions of these in `babel` declare no shorthands and change no
/// character.
const ENGLISH: &[&str] = &[
    "american",
    "australian",
    "british",
    "canadian",
    "english",
    "newzealand",
];
const FONT_PACKAGES: &[&str] = &[
    "arev",
    "avant",
    "bookman",
    "charter",
    "cmbright",
    "concmath",
    "courier",
    "ebgaramond",
    "euler",
    "eulervm",
    "fourier",
    "gentium",
    "helvet",
    "iwona",
    "kpfonts",
    "kurier",
    "libertine",
    "libertinus",
    "lmodern",
    "mathpazo",
    "mathptmx",
    "newcent",
    "newpxmath",
    "newpxtext",
    "newtxmath",
    "newtxtext",
    "palatino",
    "pxfonts",
    "stix",
    "stix2",
    "tgbonum",
    "tgheros",
    "tgpagella",
    "tgschola",
    "tgtermes",
    "times",
    "txfonts",
    "utopia",
    "xcharter",
];

/// Whether a formula keeps its meaning with this field of the metadata. Its
/// value is plain words already, see `copied_strings`. What the user sets on
/// the command line is not judged: the engine gets the same commands and
/// characters as from Pandoc.
pub(super) fn is_safe_setting(name: &str, value: &MetaValue) -> bool {
    match name {
        "documentclass" => every_word(value, &|class| DOCUMENT_CLASSES.contains(&class)),
        "fontfamily" => every_word(value, &|package| FONT_PACKAGES.contains(&package)),
        // Babel can make punctuation active. The template turns that off.
        "shorthands" => matches!(value, MetaValue::Bool(false)),
        "babeloptions" => every_word(value, &|option| option.starts_with("provide")),
        "classoption" => every_word(value, &|option| match option.split_once('=') {
            Some((key, _)) => CLASS_KEYS.contains(&key),
            None => {
                CLASS_OPTIONS.contains(&option)
                    || option.ends_with("paper")
                    || option
                        .strip_suffix("pt")
                        .is_some_and(|size| size.parse::<f32>().is_ok())
            }
        }),
        _ => true,
    }
}

/// Whether formulas keep their meaning in a language, which is a tag or a name
/// of `babel`. Many definitions of languages come with shorthands or change
/// characters and operators in formulas. The English ones do not, and neither
/// do the data files that `babel` loads for others. The one for Hebrew loads
/// more code.
pub(super) fn is_safe_language(language: &str) -> bool {
    let name = babel_name(language).unwrap_or(language);
    ENGLISH.contains(&name) || is_loaded_on_demand(name) && name != "hebrew"
}

/// The words of a setting, or nothing that is a word if it holds more than
/// text.
pub(super) fn words(value: &MetaValue) -> Vec<String> {
    let words = std::cell::RefCell::new(Vec::new());
    let is_text = every_word(value, &|word| {
        words.borrow_mut().push(word.to_owned());
        true
    });
    if is_text {
        words.into_inner()
    } else {
        vec![String::new()]
    }
}

fn every_word(value: &MetaValue, is_safe: &dyn Fn(&str) -> bool) -> bool {
    let is_safe_text = |text: &str| {
        text.split([',', ' '])
            .filter(|word| !word.is_empty())
            .all(is_safe)
    };
    match value {
        MetaValue::Bool(_) => true,
        MetaValue::String(text) => is_safe_text(text),
        MetaValue::List(values) => values.iter().all(|value| every_word(value, is_safe)),
        MetaValue::Inlines(content) => {
            // An option can be split into several of these.
            let text: Option<String> = content
                .iter()
                .map(|inline| match inline {
                    Inline::Str(text) => Some(text.as_str()),
                    Inline::Space | Inline::SoftBreak => Some(" "),
                    _ => None,
                })
                .collect();
            text.is_some_and(|text| is_safe_text(&text))
        }
        MetaValue::Blocks(blocks) => blocks.is_empty(),
        MetaValue::Map(_) => false,
    }
}

/// The formula written anew, or what in it is not supported.
pub(super) fn serialized(kind: MathType, source: &str) -> Result<String, String> {
    if kind == MathType::DisplayMath && display_environment_name(source).is_some() {
        return serialized_environment(source);
    }
    serialized_formula(kind, Formula::new(source)?)
}

fn serialized_formula(kind: MathType, mut formula: Formula) -> Result<String, String> {
    formula.numbered_depth = (kind == MathType::DisplayMath).then_some(0);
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

/// The formula written anew for ConTeXt, which is not LaTeX: only commands
/// that both have, with the same meaning.
pub(super) fn serialized_for_context(kind: MathType, source: &str) -> Result<String, String> {
    let mut formula = Formula::new(source)?;
    formula.is_for_context = true;
    let formula = serialized_formula(kind, formula)?;
    let mut rest = formula.as_str();
    while let Some((_, after)) = rest.split_once('\\') {
        let letters = after
            .find(|ch: char| !ch.is_ascii_alphabetic())
            .unwrap_or(after.len());
        let (name, after) = after.split_at(letters.max(1));
        if !CONTEXT_COMMANDS.contains(&name) {
            return Err(format!("\\{name} is not a supported command with context"));
        }
        rest = after;
    }
    // `\startformula` takes a bracket after it for its options.
    if kind == MathType::DisplayMath && formula.trim_start().starts_with('[') {
        return Ok(format!("{{}}{formula}"));
    }
    Ok(formula)
}

/// Raw TeX written anew, if it is one displayed environment and nothing else.
pub(super) fn serialized_environment(source: &str) -> Result<String, String> {
    let mut formula = Formula::new(source)?;
    formula.numbered_depth = Some(1);
    formula.display_environment()?;
    Ok(formula.output)
}

/// The name of the environment that the LaTeX writer copies as it is.
fn display_environment_name(source: &str) -> Option<&'static str> {
    let (name, _) = source
        .trim_start()
        .strip_prefix("\\begin{")?
        .split_once('}')?;
    listed(DISPLAY_ENVIRONMENTS, name)
}

/// What ends a part of a formula.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum End {
    Source,
    Brace,
    Dollar,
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
            Self::Dollar => "the character '$'",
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
    /// The depth of what has an equation number, where `\tag` and `\label`
    /// are allowed.
    numbered_depth: Option<u8>,
    is_for_context: bool,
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

/// A number with a unit, such as `-1.5ex`.
fn is_distance(text: &str) -> bool {
    let number = ["cm", "em", "ex", "in", "mm", "pt"]
        .iter()
        .find_map(|unit| text.strip_suffix(unit));
    number.is_some_and(|number| {
        let digits = number.strip_prefix('-').unwrap_or(number);
        digits.len() <= 8
            && digits.starts_with(|ch: char| ch.is_ascii_digit())
            && digits.matches('.').count() <= 1
            && digits.bytes().all(|ch| ch.is_ascii_digit() || ch == b'.')
    })
}

/// Letters of a label go through the auxiliary file of the engine.
fn is_label_character(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ":-_./+ ".contains(ch)
}

impl<'a> Formula<'a> {
    fn new(source: &'a str) -> Result<Self, String> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err("the formula is too long".to_owned());
        }
        Ok(Self {
            rest: source,
            output: String::with_capacity(source.len() * 2),
            pieces: 0,
            repetitions: 1,
            numbered_depth: None,
            is_for_context: false,
        })
    }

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

    /// Keep the space that separates a command from a letter. Spaces are not
    /// added elsewhere, because titles and bookmarks show the formula.
    fn copy_spaces(&mut self) -> Result<(), String> {
        if self.skip_spaces()? {
            self.output.push(' ');
        }
        Ok(())
    }

    /// Write a command without arguments.
    fn push_command(&mut self, name: &'static str) -> Result<(), String> {
        self.output.push('\\');
        self.output.push_str(name);
        if name.ends_with(|ch: char| ch.is_ascii_alphabetic()) {
            self.copy_spaces()?;
        } else if name == " " {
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
                '$' => return Ok(End::Dollar),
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
                // A space without a line break.
                '~' => self.output.push('~'),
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

    /// An argument: a group, or one character or symbol as TeX takes it. A
    /// symbol is written as a group, because some consist of several commands.
    fn argument(&mut self, command: &str, depth: u8) -> Result<(), String> {
        self.copy_spaces()?;
        if self.take("{") {
            return self.group(depth);
        }
        let missing = || format!("{command} without an argument in braces");
        self.count_piece()?;
        if self.take("\\") {
            self.output.push('{');
            let name = self.name()?;
            let name = [RELATIONS, SYMBOLS, OPERATORS]
                .iter()
                .find_map(|list| listed(list, name))
                .ok_or_else(missing)?;
            self.output.push('\\');
            self.output.push_str(name);
            self.output.push('}');
            self.copy_spaces()?;
        } else {
            let ch = self
                .rest
                .chars()
                .next()
                .filter(|ch| ch.is_ascii_alphanumeric() || "+-*/=".contains(*ch))
                .ok_or_else(missing)?;
            self.rest = &self.rest[ch.len_utf8()..];
            // Without braces, an alphabet of ConTeXt goes on to the end.
            if self.is_for_context && command.starts_with('\\') {
                self.output.push('{');
                self.output.push(ch);
                self.output.push('}');
            } else {
                self.output.push(ch);
            }
        }
        Ok(())
    }

    /// A subscript or superscript. TeX also takes `x_\text{max}`.
    fn script(&mut self, depth: u8) -> Result<(), String> {
        self.copy_spaces()?;
        if let Some(rest) = self.rest.strip_prefix('\\') {
            let mut ahead = Formula::new(rest)?;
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
            if self.is_for_context
                && self.rest.starts_with('[')
                && CONTEXT_OPERATORS_WITH_OPTIONS.contains(&name)
            {
                self.output.push_str("{}");
            }
        } else if let Some(&(name, arguments, repetitions)) =
            COMMANDS.iter().find(|(command, ..)| *command == name)
        {
            self.output.push('\\');
            self.output.push_str(name);
            let is_arrow = matches!(name, "xleftarrow" | "xrightarrow");
            if is_arrow && self.option(name, depth)? && self.is_for_context {
                return Err(format!(
                    "\\{name} with an optional argument, which means something else to context"
                ));
            }
            self.repeated(repetitions, |formula| {
                (0..arguments).try_for_each(|_| formula.argument(&format!("\\{name}"), depth))
            })?;
            if is_arrow && self.is_for_context && self.rest.trim_start().starts_with('{') {
                return Err(format!(
                    "\\{name} with a group after it, which context would put under the arrow"
                ));
            }
        } else if let Some(name) = listed(TEXT_COMMANDS, name) {
            self.text(name, depth)?;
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
                    let repetitions = if self.option(name, depth)? { 4 } else { 1 };
                    self.repeated(repetitions, |formula| formula.argument("\\sqrt", depth))?;
                }
                "substack" => self.substack(depth)?,
                "hline" => {
                    return Err("\\hline that does not start a row of an array".to_owned());
                }
                "tag" | "label" | "notag" | "nonumber" => {
                    if self.numbered_depth != Some(depth) {
                        return Err(format!(
                            "\\{name} that is not directly in a displayed formula"
                        ));
                    }
                    match name {
                        "tag" if self.take("*") => self.text("tag*", depth)?,
                        "tag" => self.text("tag", depth)?,
                        "label" => self.label()?,
                        "notag" => self.push_command("notag")?,
                        _ => self.push_command("nonumber")?,
                    }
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

    /// The index of a root or what stands under an arrow, if there is any. It
    /// is written in braces, so that no bracket in it can end it.
    /// Says whether there was one.
    fn option(&mut self, command: &str, depth: u8) -> Result<bool, String> {
        self.copy_spaces()?;
        if !self.take("[") {
            return Ok(false);
        }
        let not_simple = || format!("\\{command} with an optional argument that is not simple");
        let end = self.rest.find(']').ok_or_else(not_simple)?;
        let (option, rest) = self.rest.split_at(end);
        let option = option
            .strip_prefix('{')
            .and_then(|option| option.strip_suffix('}'))
            .unwrap_or(option);
        self.rest = option;
        self.output.push_str("[{");
        let end = self.repeated(4, |formula| formula.contents(depth + 1))?;
        if end != End::Source {
            return Err(not_simple());
        }
        self.output.push_str("}]");
        self.rest = &rest[1..];
        Ok(true)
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

    fn label(&mut self) -> Result<(), String> {
        self.skip_spaces()?;
        let label = self
            .rest
            .strip_prefix('{')
            .and_then(|rest| rest.split_once('}'));
        let Some((label, rest)) = label
            .filter(|(label, _)| label.chars().all(is_label_character) && !label.trim().is_empty())
        else {
            return Err("\\label without a plain name in braces".to_owned());
        };
        self.output.push_str("\\label{");
        self.output.push_str(label);
        self.output.push('}');
        self.rest = rest;
        Ok(())
    }

    fn text(&mut self, command: &'static str, depth: u8) -> Result<(), String> {
        self.repeated(TEXT_REPETITIONS, |formula| {
            formula.repeated_text(command, depth)
        })
    }

    fn repeated_text(&mut self, command: &'static str, depth: u8) -> Result<(), String> {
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
                '$' => {
                    self.output.push('$');
                    let start = self.output.len();
                    match self.contents(depth + 1)? {
                        End::Dollar => {}
                        // The brace would end the text.
                        End::Brace | End::Source => {
                            return Err(format!("a single '$' in the text of \\{command}"));
                        }
                        end => return Err(end.unexpected()),
                    }
                    if self.output[start..].trim().is_empty() {
                        self.output.truncate(start);
                        self.output.push_str("{}");
                    }
                    self.output.push('$');
                }
                '\\' => {
                    let name = self.name()?;
                    let name = listed(&["{", "}", "%", "&", "#", "_", "$", " "], name)
                        .ok_or_else(|| format!("\\{name} in the text of \\{command}"))?;
                    self.push_command(name)?;
                }
                // Two of these mark a hyphen there and do not print.
                '|' if self.is_for_context => {
                    return Err(format!(
                        "the character '|' in the text of \\{command} with context"
                    ));
                }
                _ if ch == '~' || is_text_character(ch) => self.output.push(ch),
                _ => return Err(format!("the character {ch:?} in the text of \\{command}")),
            }
        }
    }

    /// The name of an environment in braces.
    fn environment_name(&mut self, names: &[&'static str]) -> Result<&'static str, String> {
        self.skip_spaces()?;
        let name = self
            .rest
            .strip_prefix('{')
            .and_then(|rest| rest.split_once('}'));
        let Some((name, rest)) = name else {
            return Err("\\begin or \\end without a name".to_owned());
        };
        let environment = listed(names, name).ok_or_else(|| {
            if listed(DISPLAY_ENVIRONMENTS, name).is_some() {
                format!("{name} that is not a displayed formula of its own")
            } else {
                format!("{name} is not a supported environment")
            }
        })?;
        self.rest = rest;
        Ok(environment)
    }

    /// An environment whose `\begin` has been read.
    fn environment(&mut self, depth: u8) -> Result<(), String> {
        self.environment_of(ENVIRONMENTS, depth)
    }

    /// A display, with nothing before or after it.
    fn display_environment(&mut self) -> Result<(), String> {
        self.skip_spaces()?;
        if !self.take("\\begin") {
            return Err("no environment".to_owned());
        }
        self.environment_of(DISPLAY_ENVIRONMENTS, 0)?;
        self.skip_spaces()?;
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err("a displayed environment with something after it".to_owned())
        }
    }

    fn environment_of(&mut self, names: &[&'static str], depth: u8) -> Result<(), String> {
        let name = self.environment_name(names)?;
        self.output.push_str("\\begin{");
        self.output.push_str(name);
        self.output.push('}');
        if matches!(name, "aligned" | "alignedat" | "array" | "gathered") {
            self.vertical_position()?;
        }
        match name {
            "array" => self.array_columns()?,
            "alignat" | "alignat*" | "alignedat" => self.column_count(name)?,
            _ => {}
        }
        // TeX typesets these once to measure them.
        let is_measured = matches!(name, "aligned" | "alignedat" | "gathered" | "split")
            || listed(DISPLAY_ENVIRONMENTS, name).is_some();
        let repetitions = if is_measured { 2 } else { 1 };
        self.repeated(repetitions, |formula| formula.rows(name, depth))?;
        if self.environment_name(names)? != name {
            return Err(format!("\\begin{{{name}}} with another \\end"));
        }
        self.output.push_str("\\end{");
        self.output.push_str(name);
        self.output.push('}');
        Ok(())
    }

    /// Which row of an environment stands on the line of the text.
    fn vertical_position(&mut self) -> Result<(), String> {
        self.skip_spaces()?;
        for position in ["[t]", "[b]", "[c]"] {
            if self.take(position) {
                self.output.push_str(position);
                break;
            }
        }
        Ok(())
    }

    fn column_count(&mut self, name: &str) -> Result<(), String> {
        self.skip_spaces()?;
        let count = self
            .rest
            .strip_prefix('{')
            .and_then(|rest| rest.split_once('}'));
        let Some((count, rest)) = count.filter(|(count, _)| {
            matches!(count.len(), 1 | 2) && count.bytes().all(|byte| byte.is_ascii_digit())
        }) else {
            return Err(format!("{name} without a number of columns"));
        };
        self.output.push('{');
        self.output.push_str(count);
        self.output.push('}');
        self.rest = rest;
        Ok(())
    }

    /// Lines above each other, as under a sum.
    fn substack(&mut self, depth: u8) -> Result<(), String> {
        self.skip_spaces()?;
        if !self.take("{") {
            return Err("\\substack without an argument in braces".to_owned());
        }
        self.output.push_str("\\substack{");
        loop {
            match self.contents(depth + 1)? {
                End::Row => self.row_end("substack")?,
                End::Brace => break,
                end => return Err(end.unexpected()),
            }
        }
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
        for (count, column) in columns.chars().filter(|ch| *ch != ' ').enumerate() {
            if !matches!(column, 'l' | 'c' | 'r' | '|') || count == MAX_ARRAY_COLUMNS {
                return Err("array with columns other than l, c, r and |".to_owned());
            }
            self.output.push(column);
        }
        self.output.push('}');
        self.rest = rest;
        Ok(())
    }

    fn rows(&mut self, environment: &str, depth: u8) -> Result<(), String> {
        self.row_start(environment)?;
        loop {
            match self.contents(depth + 1)? {
                End::Cell => {
                    self.output.push_str("& ");
                    self.skip_spaces()?;
                }
                End::Row => self.row_end(environment)?,
                End::Environment => return Ok(()),
                end => return Err(end.unexpected()),
            }
        }
    }

    /// What follows the `\\` after a row: perhaps a star, which forbids a page
    /// break, and a distance.
    fn row_end(&mut self, environment: &str) -> Result<(), String> {
        self.output.push_str("\\\\");
        if self.take("*") {
            self.output.push('*');
        }
        if let Some((distance, rest)) = self
            .rest
            .strip_prefix('[')
            .and_then(|rest| rest.split_once(']'))
            && is_distance(distance)
        {
            self.output.push('[');
            self.output.push_str(distance);
            self.output.push(']');
            self.rest = rest;
        }
        self.output.push(' ');
        self.row_start(environment)
    }

    /// `\\` and `\begin` would take a bracket or a star for an argument.
    fn row_start(&mut self, environment: &str) -> Result<(), String> {
        self.skip_spaces()?;
        while environment == "array"
            && let Some(rest) = self.rest.strip_prefix("\\hline")
            && !rest.starts_with(|ch: char| ch.is_ascii_alphabetic())
        {
            self.rest = rest;
            self.push_command("hline")?;
        }
        if self.rest.starts_with(['[', '*']) {
            return Err("[ or * at the start of a row".to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inline(source: &str) -> Result<String, String> {
        serialized(MathType::InlineMath, source)
    }

    fn display(source: &str) -> Result<String, String> {
        serialized(MathType::DisplayMath, source)
    }

    #[test]
    fn formulas_are_written_anew() {
        for (source, expected) in [
            ("d = n / a", "d = n / a"),
            ("", "{}"),
            (" ", "{}"),
            (r"\alpha \le\beta", r"\alpha \le\beta"),
            (r"\alpha^2x", r"\alpha^2x"),
            (r"\frac12", r"\frac12"),
            (r"\frac ab x^ 2", r"\frac ab x^ 2"),
            (r"\sqrt [3] {8}", r"\sqrt [{3}] {8}"),
            (
                r"\xrightarrow[n\to\infty]{d}",
                r"\xrightarrow[{n\to\infty}]{d}",
            ),
            (r"\hat\theta + \mathbb R", r"\hat{\theta} + \mathbb R"),
            (r"x_\text{max}^\alpha", r"x_{\text{max}}^{\alpha}"),
            (r"\int\limits_0^1 x\,dx", r"\int\limits_0^1 x\,dx"),
            (r"\operatorname*{argmax}_x", r"\operatorname*{argmax}_x"),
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
            (
                r"\begin{array}{c}\hline\hline a\\\hline\end{array}",
                r"\begin{array}{c}\hline\hline a\\ \hline\end{array}",
            ),
            (
                r"\begin{alignedat} {2}a\end{alignedat}",
                r"\begin{alignedat}{2}a\end{alignedat}",
            ),
            (r"\sum_{\substack{a\\b}}", r"\sum_{\substack{a\\ b}}"),
            (
                r"\begin{array} [t]{c}a\\[-1.5ex]b\\*c\\*[2pt] d\end{array}",
                r"\begin{array}[t]{c}a\\[-1.5ex] b\\* c\\*[2pt] d\end{array}",
            ),
            (r"a~b \text{c~d}", r"a~b \text{c~d}"),
            (r"\text{if $x>0$ or $$}", r"\text{if $x>0$ or ${}$}"),
        ] {
            assert_eq!(inline(source).as_deref(), Ok(expected), "{source:?}");
            assert_eq!(inline(expected).as_deref(), Ok(expected));
        }
    }

    #[test]
    fn constructs_outside_the_grammar_are_named() {
        for (source, problem) in [
            (r"\unknown{x}", r"\unknown is not a supported command"),
            (r"\input{private-file}", r"\input is not"),
            (r"\alphaFoo", r"\alphaFoo is not"),
            (r"x \) y", r"\) is not"),
            (r"x \] y", r"\] is not"),
            (r"\text{\input{x}}", r"\input in the text of \text"),
            (r"\mbox{$\input{x}$}", r"\input is not"),
            (r"\mbox{$x}", "a single '$' in the text of"),
            (r"\mbox{$x}$}", "a single '$' in the text of"),
            (r"\text{\cancel{x}}", r"\cancel in the text of \text"),
            (
                r"\begin{align}x\end{align}",
                "align that is not a displayed formula of its own",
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
                r"\begin{matrix}a \\[\input{x}] b\end{matrix}",
                "[ or * at the start of a row",
            ),
            (
                r"\begin{matrix}a \\[2pt\input] b\end{matrix}",
                "[ or * at the start of a row",
            ),
            (
                r"\begin{matrix}a \\*[0,1] b\end{matrix}",
                "[ or * at the start of a row",
            ),
            (
                r"\begin{matrix}a \\ [0,1] b\end{matrix}",
                "[ or * at the start of a row",
            ),
            (
                r"\begin{matrix}a \\ * b\end{matrix}",
                "[ or * at the start of a row",
            ),
            (
                r"\begin{aligned}[x]a\end{aligned}",
                "[ or * at the start of a row",
            ),
            (
                r"\begin{matrix}[t]a\end{matrix}",
                "[ or * at the start of a row",
            ),
            (
                r"\begin{matrix}\hline x\end{matrix}",
                r"\hline that does not",
            ),
            (
                r"\begin{array}{c}x\hline\end{array}",
                r"\hline that does not",
            ),
            (
                r"\begin{array}{c}\hline[x]\end{array}",
                "[ or * at the start",
            ),
            (
                r"\begin{alignedat}{x}a\end{alignedat}",
                "a number of columns",
            ),
            (r"\substack{a & b}", "& outside"),
            (r"\substack{a \\[1] b}", "[ or * at the start of a row"),
            (r"x \tag{1}", r"\tag that is not directly"),
            (r"x \label{a}", r"\label that is not directly"),
            (r"\frac{1}", r"\frac without an argument"),
            (r"\hat\mathbf{x}", r"\hat without an argument"),
            (r"\sqrt[x", r"\sqrt with an optional argument"),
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
            ("x\n\ny", "a blank line"),
            ("café", "the character 'é'"),
            ("x\\", "a backslash at the end"),
        ] {
            let error = inline(source).expect_err(source);
            assert!(error.contains(problem), "{source:?}: {error}");
        }
    }

    #[test]
    fn displays_may_be_environments_with_tags_and_labels() {
        for (source, expected) in [
            (r"x \tag {1} \label{eq:a}", r"x \tag{1} \label{eq:a}"),
            (r"x \tag*{$y$}", r"x \tag*{$y$}"),
            (
                "\n\\begin{align}a&=b\\notag\\\\ c\\tag{1}\\end{align}\n",
                r"\begin{align}a& =b\notag\\ c\tag{1}\end{align}",
            ),
            (
                r"\begin{alignat*}{2}a&=b\end{alignat*}",
                r"\begin{alignat*}{2}a& =b\end{alignat*}",
            ),
            (
                r"\begin{equation}\begin{split}a\\b\end{split}\end{equation}",
                r"\begin{equation}\begin{split}a\\ b\end{split}\end{equation}",
            ),
        ] {
            assert_eq!(display(source).as_deref(), Ok(expected), "{source:?}");
            assert_eq!(display(expected).as_deref(), Ok(expected));
        }
        for (source, problem) in [
            (r"\begin{align}a\end{align} b", "something after it"),
            (r"\begin{align}a\end{align*}", "with another \\end"),
            (r"a\begin{align}a\end{align}", "of its own"),
            (
                r"\begin{align}\begin{gather}a\end{gather}\end{align}",
                "of its own",
            ),
            (r"\begin{align}{a\tag{1}}\end{align}", "not directly in"),
            (r"\begin{align*}[a]\end{align*}", "[ or * at the start"),
            (r"\begin{alignat}a\end{alignat}", "a number of columns"),
            (r"\begin{alignat}{\input}a\end{alignat}", "a number of"),
            (r"\label{a}}b", "closing brace"),
            (r"\label{\input{a}}", "a plain name"),
            (r"\label{é}", "a plain name"),
            (r"\label{}", "a plain name"),
            (r"\tag{\input{a}}", r"\input in the text of \tag"),
            (r"x_{a \tag{1}}", "not directly in"),
            (r"\text{$x \tag{1}$}", "not directly in"),
        ] {
            let error = display(source).expect_err(source);
            assert!(error.contains(problem), "{source:?}: {error}");
        }
        for source in [
            r"x",
            r"\begin{matrix}x\end{matrix}",
            r"\begin{align}x\end{align}\input{a}",
            r"\input{a}\begin{align}x\end{align}",
            "\\begin{align}x\n\ny\\end{align}",
        ] {
            assert!(serialized_environment(source).is_err(), "{source:?}");
        }
    }

    #[test]
    fn only_listed_classes_and_options_go_with_formulas() {
        let value = |text: &str| MetaValue::String(text.into());
        for (name, setting, is_safe) in [
            ("documentclass", value("scrartcl"), true),
            ("documentclass", value("ltxdoc"), false),
            ("fontfamily", value("libertinus"), true),
            ("fontfamily", value("shortvrb"), false),
            ("classoption", value("twocolumn, 12pt"), true),
            ("classoption", value("activeacute"), false),
            ("babeloptions", value("activegrave"), false),
            ("shorthands", MetaValue::Bool(true), false),
            ("shorthands", MetaValue::Bool(false), true),
            ("classoption", value("a5paper DIV=12"), true),
            ("classoption", value("french"), false),
            ("classoption", value("main=french"), false),
            ("geometry", value("margin=1in"), true),
            (
                "classoption",
                MetaValue::Inlines(vec![
                    Inline::Str("active".into()),
                    Inline::Str("acute".into()),
                ]),
                false,
            ),
            (
                "documentclass",
                MetaValue::List(vec![MetaValue::Inlines(vec![Inline::Str("ltxdoc".into())])]),
                false,
            ),
        ] {
            assert_eq!(
                is_safe_setting(name, &setting),
                is_safe,
                "{name} {setting:?}"
            );
        }
    }

    #[test]
    fn only_languages_that_leave_formulas_alone_go_with_them() {
        for language in ["en", "en-GB", "en_US", "ru", "zh-Hans", "ar", "british"] {
            assert!(is_safe_language(language), "{language}");
        }
        for language in [
            "fr", "de-AT", "es", "tr", "he", "french", "ngerman", "xx", "",
        ] {
            assert!(!is_safe_language(language), "{language}");
        }
        assert_eq!(words(&MetaValue::Map(Default::default())), [""]);
    }

    #[test]
    fn depth_size_and_repeated_typesetting_are_bounded() {
        let nested = |open: &str, close: &str, depth| {
            inline(&format!("{}x{}", open.repeat(depth), close.repeat(depth)))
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
            (r"\widehat{", "}"),
            (r"\sqrt[3]{", "}"),
            (r"\text{$", "$}"),
            (r"\begin{aligned}", r"\end{aligned}"),
        ] {
            assert!(nested(open, close, 4).is_ok(), "{open}");
            assert!(
                nested(open, close, 20).unwrap_err().contains("too complex"),
                "{open}"
            );
        }
        assert!(inline(&"x".repeat(MAX_SOURCE_BYTES + 1)).is_err());
    }

    /// Check a formula that the serializer wrote without its own parser: every
    /// control sequence is known, nothing else is special to TeX and the
    /// braces are balanced.
    fn check_output(kind: MathType, output: &str) {
        const STRUCTURE: &[&str] = &[
            "\\",
            "begin",
            "end",
            "hline",
            "label",
            "left",
            "limits",
            "middle",
            "nolimits",
            "nonumber",
            "not",
            "notag",
            "operatorname",
            "right",
            "sqrt",
            "substack",
            "tag",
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
        // `None` stands for a formula in text, `Some` for the braces of a text.
        let mut braces = 0;
        let mut modes: Vec<Option<i32>> = Vec::new();
        let mut substacks = Vec::new();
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
                        let is_display = DISPLAY_ENVIRONMENTS.contains(&environment);
                        assert!(
                            is_display && (environments.is_empty() || name == "end")
                                || ENVIRONMENTS.contains(&environment),
                            "{output:?}"
                        );
                        if name == "begin" {
                            environments.push(environment);
                        } else {
                            assert_eq!(environments.pop(), Some(environment), "{output:?}");
                        }
                    }
                    if TEXT_COMMANDS.contains(&name) || name == "tag" {
                        rest = rest.strip_prefix('*').unwrap_or(rest);
                        assert!(rest.starts_with('{'), "{output:?}");
                        modes.push(Some(braces));
                    }
                    if name == "substack" {
                        substacks.push(braces);
                    }
                    if name == "\\" {
                        assert!(
                            !environments.is_empty() || !substacks.is_empty(),
                            "{output:?}"
                        );
                        rest = rest.strip_prefix('*').unwrap_or(rest);
                        if let Some(option) = rest.strip_prefix('[') {
                            let (distance, after) = option.split_once(']').unwrap();
                            assert!(is_distance(distance), "{output:?}");
                            rest = after;
                        } else {
                            assert!(!rest.trim_start().starts_with(['[', '*']), "{output:?}");
                        }
                    }
                }
                '{' => braces += 1,
                '}' => {
                    braces -= 1;
                    assert!(braces >= 0, "{output:?}");
                    if modes.last() == Some(&Some(braces)) {
                        modes.pop();
                    }
                    if substacks.last() == Some(&braces) {
                        substacks.pop();
                    }
                }
                // A formula may only start in a text and end in that formula.
                '$' => match modes.last() {
                    Some(Some(_)) => {
                        assert!(!rest.starts_with('$'), "{output:?}");
                        modes.push(None);
                    }
                    Some(None) => {
                        modes.pop();
                    }
                    None => panic!("{output:?}"),
                },
                '^' | '_' => assert!(
                    rest.trim_start_matches(' ')
                        .starts_with(|ch: char| ch.is_ascii_alphanumeric()
                            || "{+-*/=".contains(ch)),
                    "{output:?}"
                ),
                '&' => assert!(!environments.is_empty(), "{output:?}"),
                _ => assert!(
                    !"%#\n\r\t".contains(ch) && !ch.is_control(),
                    "{ch:?} in {output:?}"
                ),
            }
        }
        assert_eq!(braces, 0, "{output:?}");
        assert!(environments.is_empty(), "{output:?}");
        assert!(modes.is_empty(), "{output:?}");
        assert_eq!(serialized(kind, output).as_deref(), Ok(output));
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
                assert!(inline(&source).is_err(), "{source}");
                let is_numbering = matches!(name, "label" | "tag");
                assert!(display(&source).is_err() || is_numbering, "{source}");
                assert!(serialized_environment(&source).is_err(), "{source}");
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
                match self.below(13) {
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
                        let columns = match name {
                            "array" => "{l|r}\\hline ",
                            "alignedat" => "{2}",
                            _ => "",
                        };
                        formula += &format!(
                            "\\begin{{{name}}}{columns}{} & {}\\\\ {}\\end{{{name}}}",
                            inner(self),
                            inner(self),
                            inner(self)
                        );
                    }
                    7 => {
                        formula += &format!(
                            "\\{}{{a \\% ß ${}$}}",
                            self.pick(TEXT_COMMANDS),
                            inner(self)
                        );
                    }
                    8 => formula += &format!("\\not\\{} ", self.pick(RELATIONS)),
                    9 => formula += &format!("\\sqrt[3]{{{}}}", inner(self)),
                    11 => {
                        formula += &format!("\\substack{{{}\\\\ {}}}", inner(self), inner(self));
                    }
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
            "\\tag{",
            "\\tag*{$",
            "\\label{a}",
            "\\label{",
            "\\hline",
            "\\\\[2pt]",
            "\\\\*",
            "[t]",
            "\\notag",
            "\\substack{",
            "\\begin{align}",
            "\\end{align}",
            "\\xrightarrow[",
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
        for round in 0..16_000 {
            let is_damaged = round % 3 != 0;
            let mut source = random.formula(3);
            let is_display = round % 2 == 0;
            if is_display && random.below(2) == 0 {
                let name = random.pick(DISPLAY_ENVIRONMENTS);
                let columns = if name.starts_with("alignat") {
                    "{2}"
                } else {
                    ""
                };
                let tag = random.pick(&["", "\\tag{a $b$}", "\\label{a:b}", "\\notag"]);
                source = format!(
                    "\\begin{{{name}}}{columns}{source}&{}{tag}\\\\ x\\end{{{name}}}",
                    random.formula(1)
                );
            }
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
            let kind = if is_display {
                MathType::DisplayMath
            } else {
                MathType::InlineMath
            };
            if let Ok(output) = serialized(kind, &source) {
                accepted[usize::from(is_damaged)] += 1;
                check_output(kind, &output);
            }
            if let Ok(output) = serialized_environment(&source) {
                check_output(MathType::DisplayMath, &output);
            }
        }
        // The check would be empty if the grammar refused nearly all of them.
        assert!(accepted[0] > 2_000 && accepted[1] > 200, "{accepted:?}");
    }

    #[test]
    fn formulas_for_context_keep_their_text_and_meaning() {
        for (source, expected) in [
            (r"\mathbb R x", r"\mathbb {R} x"),
            (r"\frac12", r"\frac{1}{2}"),
            (r"x_2^\mathrm{T}", r"x_2^{\mathrm{T}}"),
            (r"\int [f+g]dx", r"\int {}[f+g]dx"),
            (r"\sum\limits[a]", r"\sum\limits{}[a]"),
            (r"\sum_0 [a]", r"\sum_0 [a]"),
            (r"\sin [a]", r"\sin [a]"),
            (r"\xrightarrow{n} [b]", r"\xrightarrow{n} [b]"),
            (r"\text{if $x>0$ [1]}", r"\text{if $x>0$ [1]}"),
            (r"\left(a\middle|b\right)", r"\left(a\middle|b\right)"),
        ] {
            let formula = serialized_for_context(MathType::InlineMath, source);
            assert_eq!(formula.as_deref(), Ok(expected), "{source}");
            let again = serialized_for_context(MathType::InlineMath, expected);
            assert_eq!(again.as_deref(), Ok(expected), "{source}");
        }
        for (source, problem) in [
            (r"\xrightarrow[a]{b}", "optional argument"),
            (r"\xleftarrow{b} {c}", "group after it"),
            (r"\text{a|b}", "'|' in the text"),
            (r"\text{\ctxlua{x}}", r"\ctxlua in the text"),
            (r"\begin{matrix}a\end{matrix}", r"\begin is not"),
            (r"\operatorname{x}", r"\operatorname is not"),
            (r"\ntriangleleft", r"\ntriangleleft is not"),
            (r"\cancel{x}", r"\cancel is not"),
        ] {
            let error = serialized_for_context(MathType::InlineMath, source).unwrap_err();
            assert!(error.contains(problem), "{source}: {error}");
        }
    }

    #[test]
    fn context_gets_only_reviewed_commands_of_the_tables() {
        for name in CONTEXT_COMMANDS {
            let is_known = [RELATIONS, SYMBOLS, OPERATORS, CONTROL_SYMBOLS]
                .into_iter()
                .chain([DELIMITERS, DELIMITER_SIZES])
                .any(|list| list.contains(name))
                || COMMANDS.iter().any(|(command, ..)| command == name)
                || TEXT_COMMANDS.contains(name)
                || [
                    "left", "middle", "right", "limits", "nolimits", "not", "sqrt",
                ]
                .contains(name);
            assert!(is_known, "{name}");
        }
        let mut random = Random(0x2545_f491_4f6c_dd1d);
        let mut accepted = 0;
        for round in 0..8_000 {
            let kind = [MathType::InlineMath, MathType::DisplayMath][round % 2];
            let prefix = ["", "[a]", " [style=\\hostile]", "x"][round % 4];
            let source = format!("{prefix}{}", random.formula(2));
            let Ok(output) = serialized_for_context(kind, &source) else {
                continue;
            };
            accepted += 1;
            check_output(kind, &output);
            // Writing it anew once more, as the last check does, changes nothing.
            assert_eq!(
                serialized_for_context(kind, &output).as_deref(),
                Ok(output.as_str())
            );
            if kind == MathType::DisplayMath {
                assert!(!output.trim_start().starts_with('['), "{output:?}");
            }
            let names = output.split('\\').skip(1).map(|rest| {
                let letters = rest
                    .find(|ch: char| !ch.is_ascii_alphabetic())
                    .unwrap_or(rest.len());
                &rest[..letters.max(rest.chars().next().map_or(0, char::len_utf8))]
            });
            for name in names {
                assert!(CONTEXT_COMMANDS.contains(&name), "{name:?} in {output:?}");
            }
        }
        assert!(accepted > 500, "{accepted}");
    }

    #[test]
    fn every_corpus_formula_is_supported() {
        let corpus = crate::json::decode(include_bytes!(
            "../../tests/compat/pdf/writer/formula-corpus.json"
        ))
        .unwrap();
        let mut count = 0;
        crate::writer::walk_document_inlines(&corpus, &mut |event| {
            if let crate::writer::InlineEvent::Math(kind, source) = event {
                count += 1;
                check_output(kind, &serialized(kind, source)?);
            }
            Ok::<(), String>(())
        })
        .unwrap();
        assert!(count >= 150, "{count}");
    }
}
