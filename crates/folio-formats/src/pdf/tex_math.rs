//! Parse formulas with a small, closed grammar and write them anew. This is
//! not a TeX sanitizer: what the engine gets is composed of the names in the
//! tables below, of checked characters and of braces that are balanced by
//! construction. The source of a formula is never passed on.
//!
//! No token may end the surrounding math, start a comment, define, expand or
//! read anything, or scan arguments beyond its own. Every name is defined by
//! the packages that the default LaTeX template loads, some of them only with
//! the engines that load `unicode-math`. Definitions and comments of a formula
//! are carried out in `macros` and never written. The executable, command-line
//! options, templates and includes remain trusted.

mod macros;

use crate::latex::{escape::babel_name, variables::is_loaded_on_demand};
use folio_core::model::{Inline, MathType, MetaValue};

const MAX_GROUP_DEPTH: u8 = 32;
const MAX_SOURCE_BYTES: usize = 64 * 1024;
/// How many pieces TeX may typeset for one formula. Some commands typeset
/// their argument several times, so that nesting them takes exponential time.
const MAX_TYPESET_PIECES: u32 = 200_000;
const MAX_ARRAY_COLUMNS: usize = 64;
/// How long the columns of an array may be with what stands between them.
const MAX_COLUMNS_BYTES: usize = 4_096;

/// Symbols that `\not` can strike out.
const RELATIONS: &[&str] = &[
    "Bumpeq",
    "Doteq",
    "Downarrow",
    "Join",
    "Leftarrow",
    "Leftrightarrow",
    "Lleftarrow",
    "Longleftarrow",
    "Longleftrightarrow",
    "Longrightarrow",
    "Lsh",
    "Relbar",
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
    "backepsilon",
    "backsim",
    "backsimeq",
    "because",
    "between",
    "blacktriangleleft",
    "blacktriangleright",
    "bowtie",
    "bumpeq",
    "circeq",
    "circlearrowleft",
    "circlearrowright",
    "coloneq",
    "cong",
    "curlyeqprec",
    "curlyeqsucc",
    "curvearrowleft",
    "curvearrowright",
    "dasharrow",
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
    "eqdef",
    "eqsim",
    "eqslantgtr",
    "eqslantless",
    "equiv",
    "exists",
    "fallingdotseq",
    "frown",
    "ge",
    "geq",
    "geqq",
    "geqslant",
    "gets",
    "gg",
    "ggg",
    "gggtr",
    "gnapprox",
    "gneq",
    "gneqq",
    "gnsim",
    "gtrapprox",
    "gtrdot",
    "gtreqless",
    "gtreqqless",
    "gtrless",
    "gtrsim",
    "gvertneqq",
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
    "lessdot",
    "lesseqgtr",
    "lesseqqgtr",
    "lessgtr",
    "lesssim",
    "lhd",
    "ll",
    "lll",
    "llless",
    "lnapprox",
    "lneq",
    "lneqq",
    "lnsim",
    "longleftarrow",
    "longleftrightarrow",
    "longmapsto",
    "longrightarrow",
    "looparrowleft",
    "looparrowright",
    "lvertneqq",
    "mapsto",
    "mid",
    "models",
    "multimap",
    "nLeftarrow",
    "nLeftrightarrow",
    "nRightarrow",
    "nVDash",
    "nVdash",
    "ncong",
    "ne",
    "nearrow",
    "neq",
    "ngeq",
    "ngeqq",
    "ngeqslant",
    "ngtr",
    "ni",
    "nleftarrow",
    "nleftrightarrow",
    "nleq",
    "nleqq",
    "nleqslant",
    "nless",
    "nmid",
    "notin",
    "nparallel",
    "nprec",
    "npreceq",
    "nrightarrow",
    "nshortmid",
    "nshortparallel",
    "nsim",
    "nsubseteq",
    "nsubseteqq",
    "nsucc",
    "nsucceq",
    "nsupseteq",
    "nsupseteqq",
    "ntriangleleft",
    "ntrianglelefteq",
    "ntriangleright",
    "ntrianglerighteq",
    "nvDash",
    "nvdash",
    "nwarrow",
    "owns",
    "parallel",
    "perp",
    "pitchfork",
    "prec",
    "precapprox",
    "preccurlyeq",
    "preceq",
    "precnapprox",
    "precneqq",
    "precnsim",
    "precsim",
    "propto",
    "relbar",
    "restriction",
    "rhd",
    "rightarrow",
    "rightarrowtail",
    "rightharpoondown",
    "rightharpoonup",
    "rightleftarrows",
    "rightleftharpoons",
    "rightrightarrows",
    "rightsquigarrow",
    "risingdotseq",
    "searrow",
    "shortmid",
    "shortparallel",
    "sim",
    "simeq",
    "smallfrown",
    "smallsmile",
    "smile",
    "sqsubset",
    "sqsubseteq",
    "sqsupset",
    "sqsupseteq",
    "subset",
    "subseteq",
    "subseteqq",
    "subsetneq",
    "subsetneqq",
    "succ",
    "succapprox",
    "succcurlyeq",
    "succeq",
    "succnapprox",
    "succneqq",
    "succnsim",
    "succsim",
    "supset",
    "supseteq",
    "supseteqq",
    "supsetneq",
    "supsetneqq",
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
    "unlhd",
    "unrhd",
    "uparrow",
    "updownarrow",
    "upharpoonleft",
    "upharpoonright",
    "upuparrows",
    "vDash",
    "varpropto",
    "varsubsetneq",
    "varsubsetneqq",
    "varsupsetneq",
    "varsupsetneqq",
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
    "Finv",
    "Game",
    "Gamma",
    "Im",
    "Lambda",
    "Omega",
    "P",
    "Phi",
    "Pi",
    "Psi",
    "Re",
    "S",
    "Sigma",
    "Theta",
    "Upsilon",
    "Vert",
    "Xi",
    "adots",
    "aleph",
    "allowbreak",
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
    "circledR",
    "circledS",
    "circledast",
    "circledcirc",
    "circleddash",
    "clubsuit",
    "colon",
    "complement",
    "copyright",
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
    "doublebarwedge",
    "doublecap",
    "doublecup",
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
    "hdots",
    "heartsuit",
    "hfil",
    "hfill",
    "hslash",
    "imath",
    "infty",
    "intercal",
    "iota",
    "jmath",
    "joinrel",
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
    "lhook",
    "llcorner",
    "lnot",
    "lor",
    "lozenge",
    "lq",
    "lrcorner",
    "ltimes",
    "lvert",
    "maltese",
    "mathdollar",
    "mathellipsis",
    "mathparagraph",
    "mathsection",
    "mathsterling",
    "mathstrut",
    "mathunderscore",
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
    "nobreak",
    "nobreakspace",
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
    "pounds",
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
    "rhook",
    "rightthreetimes",
    "rq",
    "rtimes",
    "rvert",
    "scriptscriptstyle",
    "scriptstyle",
    "setminus",
    "sharp",
    "sigma",
    "slash",
    "smallsetminus",
    "spadesuit",
    "sphericalangle",
    "sqcap",
    "sqcup",
    "square",
    "star",
    "strut",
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
    "varbigtriangledown",
    "varbigtriangleup",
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
    "yen",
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
    "bigsqcap",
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
    "intop",
    "ker",
    "lg",
    "lim",
    "liminf",
    "limsup",
    "ln",
    "log",
    "max",
    "min",
    "oiiint",
    "oiint",
    "oint",
    "ointop",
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
    "Arrowvert",
    "Downarrow",
    "Uparrow",
    "Updownarrow",
    "Vert",
    "arrowvert",
    "backslash",
    "bracevert",
    "downarrow",
    "lVert",
    "langle",
    "lbrace",
    "lbrack",
    "lceil",
    "lfloor",
    "lgroup",
    "llcorner",
    "lmoustache",
    "lrcorner",
    "lvert",
    "rVert",
    "rangle",
    "rbrace",
    "rbrack",
    "rceil",
    "rfloor",
    "rgroup",
    "rmoustache",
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
    ("Acute", 1, 1),
    ("Bar", 1, 1),
    ("Bbb", 1, 1),
    ("Breve", 1, 1),
    ("Check", 1, 1),
    ("Ddot", 1, 1),
    ("Dot", 1, 1),
    ("Grave", 1, 1),
    ("Hat", 1, 1),
    ("Tilde", 1, 1),
    ("Vec", 1, 1),
    ("acute", 1, 1),
    ("bar", 1, 1),
    ("bcancel", 1, 4),
    ("binom", 2, 1),
    ("bold", 1, 1),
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
    ("ensuremath", 1, 1),
    ("frac", 2, 1),
    ("frak", 1, 1),
    ("grave", 1, 1),
    ("hat", 1, 1),
    ("hphantom", 1, 4),
    ("lefteqn", 1, 1),
    ("mathbb", 1, 1),
    ("mathbf", 1, 1),
    ("mathbin", 1, 1),
    ("mathcal", 1, 1),
    ("mathchoice", 4, 1),
    ("mathclose", 1, 1),
    ("mathfrak", 1, 1),
    ("mathinner", 1, 1),
    ("mathit", 1, 1),
    ("mathnormal", 1, 1),
    ("mathop", 1, 1),
    ("mathopen", 1, 1),
    ("mathord", 1, 1),
    ("mathpunct", 1, 1),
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
    ("overunderset", 3, 3),
    ("phantom", 1, 4),
    ("pmb", 1, 12),
    ("pmod", 1, 1),
    ("pod", 1, 1),
    ("shoveleft", 1, 2),
    ("shoveright", 1, 2),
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
    "clap",
    "emph",
    "fbox",
    "hbox",
    "llap",
    "mbox",
    "rlap",
    "text",
    "textbf",
    "textit",
    "textmd",
    "textnormal",
    "textrm",
    "textsc",
    "textsf",
    "textsl",
    "textsubscript",
    "textsuperscript",
    "texttt",
    "textup",
];

/// How often TeX typesets the text of the commands above: `\text` prepares it
/// for all four sizes.
const TEXT_REPETITIONS: u32 = 4;

/// Alphabets and brackets of `unicode-math`, each with one argument. The
/// template loads that package only for the engines that read Unicode; with
/// pdfTeX these are undefined and end the run, as they do from Pandoc.
const UNICODE_MATH_COMMANDS: &[&str] = &[
    "mathbbit",
    "mathbfcal",
    "mathbffrak",
    "mathbfit",
    "mathbfscr",
    "mathbfsf",
    "mathbfsfit",
    "mathbfsfup",
    "mathbfup",
    "mathscr",
    "mathsfit",
    "mathsfup",
    "mathup",
    "overbracket",
    "overparen",
    "symbb",
    "symbbit",
    "symbf",
    "symbfcal",
    "symbffrak",
    "symbfit",
    "symbfscr",
    "symbfsf",
    "symbfsfit",
    "symbfsfup",
    "symbfup",
    "symcal",
    "symfrak",
    "symit",
    "symliteral",
    "symnormal",
    "symrm",
    "symscr",
    "symsf",
    "symsfit",
    "symsfup",
    "symtt",
    "symup",
    "underbracket",
    "underparen",
    "widecheck",
    "wideutilde",
];

/// Commands that change the font of the rest of their group, in a formula. The
/// sizes change nothing there.
const FORMULA_SWITCHES: &[&str] = &["bf", "cal", "it", "mit", "rm", "sc", "sf", "sl", "tt"];
const SIZE_SWITCHES: &[&str] = &[
    "Huge",
    "LARGE",
    "Large",
    "footnotesize",
    "huge",
    "large",
    "normalsize",
    "scriptsize",
    "small",
    "tiny",
];
const TEXT_SWITCHES: &[&str] = &[
    "bf",
    "bfseries",
    "em",
    "it",
    "itshape",
    "mdseries",
    "normalfont",
    "rm",
    "rmfamily",
    "sc",
    "scshape",
    "sf",
    "sffamily",
    "sl",
    "slshape",
    "tt",
    "ttfamily",
    "upshape",
];

/// Characters and spaces that are commands in text.
const TEXT_SYMBOLS: &[&str] = &[
    "!",
    ",",
    "-",
    "/",
    ":",
    ";",
    ">",
    "AA",
    "AE",
    "DH",
    "DJ",
    "L",
    "LaTeX",
    "LaTeXe",
    "NG",
    "O",
    "OE",
    "P",
    "S",
    "TH",
    "TeX",
    "aa",
    "ae",
    "copyright",
    "dag",
    "ddag",
    "dh",
    "dj",
    "dots",
    "enspace",
    "guillemotleft",
    "guillemotright",
    "hfil",
    "hfill",
    "i",
    "j",
    "l",
    "ldots",
    "lq",
    "ng",
    "nobreakspace",
    "o",
    "oe",
    "pounds",
    "qquad",
    "quad",
    "rq",
    "slash",
    "ss",
    "strut",
    "textasciicircum",
    "textasciitilde",
    "textasteriskcentered",
    "textbackslash",
    "textbar",
    "textbraceleft",
    "textbraceright",
    "textbullet",
    "textcent",
    "textcopyright",
    "textdagger",
    "textdaggerdbl",
    "textdegree",
    "textdiv",
    "textdollar",
    "textellipsis",
    "textemdash",
    "textendash",
    "texteuro",
    "textexclamdown",
    "textgreater",
    "textless",
    "textmu",
    "textonehalf",
    "textonequarter",
    "textparagraph",
    "textperiodcentered",
    "textpm",
    "textquestiondown",
    "textquotedbl",
    "textquotedblleft",
    "textquotedblright",
    "textquoteleft",
    "textquoteright",
    "textquotesingle",
    "textregistered",
    "textsection",
    "textsterling",
    "textthreequarters",
    "texttimes",
    "texttrademark",
    "textunderscore",
    "textvisiblespace",
    "textyen",
    "th",
    "thinspace",
];

/// Commands that put an accent on a letter of text.
const TEXT_ACCENTS: &[&str] = &[
    "\"", "'", ".", "=", "H", "^", "`", "b", "c", "d", "k", "r", "t", "u", "v", "~",
];

/// What LaTeX defines under short names that formulas like to give to macros
/// of their own. `\newcommand` refuses these.
const LATEX_NAMES: &[&str] = &[
    "AA", "AE", "DH", "DJ", "H", "L", "NG", "O", "OE", "P", "S", "SS", "TH", "a", "aa", "ae", "b",
    "c", "d", "dh", "dj", "em", "i", "j", "k", "l", "ng", "o", "oe", "r", "ss", "t", "th", "u",
    "v",
];

/// The colors that `xcolor` knows without options. A document names one of
/// them: an expression or a list of numbers is more than a name.
const COLORS: &[&str] = &[
    "black",
    "blue",
    "brown",
    "cyan",
    "darkgray",
    "gray",
    "green",
    "lightgray",
    "lime",
    "magenta",
    "olive",
    "orange",
    "pink",
    "purple",
    "red",
    "teal",
    "violet",
    "white",
    "yellow",
];

const LENGTH_UNITS: &[&str] = &[
    "bp", "cc", "cm", "dd", "em", "ex", "in", "mm", "pc", "pt", "sp",
];
const MATH_UNITS: &[&str] = &["mu"];

/// Commands that stand between the two parts of a fraction. They split
/// everything in their group, and the groups are written as they are read.
const INFIX_FRACTIONS: &[&str] = &["atop", "brace", "brack", "choose", "over"];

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
    "subarray",
    "vmatrix",
];

/// Environments that are made of an `array`.
const ARRAYS: &[&str] = &[
    "Bmatrix", "Vmatrix", "array", "bmatrix", "cases", "matrix", "pmatrix", "vmatrix",
];

/// Where `\\` takes a distance in brackets also after a space. `line` stands
/// for a formula outside of every environment.
const DISTANCE_AFTER_SPACE: &[&str] = &["array", "eqnarray", "eqnarray*", "line"];

/// Displays with lines of text between their rows.
const DISPLAYS_WITH_TEXT: &[&str] = &[
    "align", "align*", "alignat", "alignat*", "flalign", "flalign*", "gather", "gather*",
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
    if display_environment_name(source).is_some() {
        return serialized_environment(source);
    }
    check_length(source)?;
    let source = macros::expanded(source, false)?;
    serialized_formula(kind, Formula::new(&source)?)
}

fn serialized_formula(kind: MathType, mut formula: Formula) -> Result<String, String> {
    formula.numbered_depth = (kind == MathType::DisplayMath).then_some(0);
    loop {
        match formula.contents(0)? {
            End::Source => break,
            // LaTeX breaks the line of a formula in text there, and does
            // nothing in a displayed one.
            End::Row if !formula.is_for_context => formula.row_end("line")?,
            end => return Err(end.unexpected()),
        }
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
    check_length(source)?;
    let source = macros::expanded(source, true)?;
    let mut formula = Formula::new(&source)?;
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
    check_length(source)?;
    let source = macros::expanded(source, false)?;
    let mut formula = Formula::new(&source)?;
    formula.numbered_depth = Some(1);
    formula.display_environment()?;
    Ok(formula.output)
}

fn check_length(source: &str) -> Result<(), String> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err("the formula is too long".to_owned());
    }
    Ok(())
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
    Parenthesis,
    Infix,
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
            Self::Parenthesis => "\\) is not a supported command",
            Self::Infix => "\\over or \\of without \\buildrel or \\root",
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
    /// The displayed environment around it all.
    display: Option<&'static str>,
    /// What ends the first argument of `\buildrel` or `\root`, and where.
    infix: Option<(&'static str, u8)>,
    is_for_context: bool,
}

/// The columns of an array.
#[derive(Default)]
struct Columns {
    output: String,
    /// Whether each holds text, as `p` does, and not a formula.
    are_text: Vec<bool>,
    /// What TeX typesets between the columns of each row.
    pieces_between: u32,
}

fn unsupported_command(name: &str) -> String {
    format!("\\{name} is not a supported command")
}

fn listed(list: &[&'static str], name: &str) -> Option<&'static str> {
    list.iter().find(|entry| **entry == name).copied()
}

/// Whether the grammar gives this name a meaning.
fn is_known_command(name: &str) -> bool {
    [
        RELATIONS,
        SYMBOLS,
        OPERATORS,
        DELIMITERS,
        DELIMITER_SIZES,
        TEXT_COMMANDS,
        UNICODE_MATH_COMMANDS,
        FORMULA_SWITCHES,
        SIZE_SWITCHES,
        TEXT_SWITCHES,
        TEXT_SYMBOLS,
        INFIX_FRACTIONS,
        &[
            "color",
            "eqref",
            "href",
            "hspace",
            "kern",
            "label",
            "not",
            "operatorname",
            "ref",
            "rule",
            "sqrt",
            "substack",
            "tag",
            "textcolor",
            "url",
        ],
    ]
    .iter()
    .any(|list| list.contains(&name))
        || COMMANDS.iter().any(|(command, ..)| *command == name)
}

/// A command whose arguments are formulas: its name, their number, and how
/// often TeX typesets them.
fn formula_command(name: &str) -> Option<(&'static str, u8, u32)> {
    let command = COMMANDS.iter().find(|(command, ..)| *command == name);
    command
        .copied()
        .or_else(|| listed(UNICODE_MATH_COMMANDS, name).map(|name| (name, 1, 1)))
}

fn is_plain_character(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
        || "+-=*/(),.<>[]|:;!?'\"`@".contains(ch)
        || is_character_beyond_ascii(ch)
}

/// A letter, digit, sign or symbol of Unicode, but nothing invisible. pdfTeX
/// sets only a few of them and ends with an error at the others, with the same
/// message as from Pandoc.
fn is_character_beyond_ascii(ch: char) -> bool {
    !ch.is_ascii()
        && (ch.is_alphanumeric()
            || matches!(ch,
                '\u{a1}'..='\u{ac}' | '\u{ae}'..='\u{bf}' | '×' | '÷'
                // Punctuation, without the marks of direction and line ends.
                | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205e}'
                // Raised and lowered signs, currencies.
                | '\u{207a}'..='\u{207e}' | '\u{208a}'..='\u{208e}' | '\u{20a0}'..='\u{20c0}'
                // Letters as symbols, arrows, operators, shapes.
                | '\u{2100}'..='\u{23ff}' | '\u{2500}'..='\u{2bff}'
                | '\u{1d400}'..='\u{1d7ff}'
                // Punctuation of Chinese, Japanese and Korean.
                | '\u{3001}'..='\u{3020}' | '\u{ff01}'..='\u{ff5e}'))
}

/// Text is typeset like the prose of the document, so that letters of every
/// script may stand in it.
fn is_text_character(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
        || " +-=*/(),.<>[]|:;!?'`\"@".contains(ch)
        || is_character_beyond_ascii(ch)
}

/// A number with a unit, such as `-1.5ex`, and what follows it. It is written
/// in one way, with a digit before the point.
fn distance<'s>(source: &'s str, units: &[&str]) -> Option<(String, &'s str)> {
    let source = source.trim_start_matches(' ');
    let (sign, number) = match source.strip_prefix('-') {
        Some(number) => ("-", number),
        None => ("", source.strip_prefix('+').unwrap_or(source)),
    };
    let end = number.find(|ch: char| !ch.is_ascii_digit() && ch != '.')?;
    let (number, rest) = number.split_at(end);
    let (whole, part) = number.split_once('.').unwrap_or((number, ""));
    if number.len() > 8 || part.contains('.') || whole.len() + part.len() == 0 {
        return None;
    }
    let rest = rest.trim_start_matches(' ');
    let unit = units.iter().find(|unit| rest.starts_with(**unit))?;
    let whole = if whole.is_empty() { "0" } else { whole };
    let point = if part.is_empty() { "" } else { "." };
    Some((
        format!("{sign}{whole}{point}{part}{unit}"),
        &rest[unit.len()..],
    ))
}

/// A distance with nothing else.
fn whole_distance(source: &str, units: &[&str]) -> Option<String> {
    let (distance, rest) = distance(source, units)?;
    rest.trim_matches(' ').is_empty().then_some(distance)
}

/// A web or mail address written anew. Nothing else can be linked: `hyperref`
/// makes other schemes open files and start programs. TeX reads `#`, `%` and
/// `&` in an address only after a backslash in every place.
fn address(source: &str) -> Option<String> {
    let schemes = ["http://", "https://", "mailto:"];
    if !schemes.iter().any(|scheme| source.starts_with(scheme)) {
        return None;
    }
    let mut output = String::with_capacity(source.len());
    let mut characters = source.chars();
    while let Some(ch) = characters.next() {
        match ch {
            '\\' => {
                let escaped = characters.next().filter(|ch| "#%&_".contains(*ch))?;
                output.push('\\');
                output.push(escaped);
            }
            '#' | '&' => {
                output.push('\\');
                output.push(ch);
            }
            _ if ch.is_ascii_alphanumeric() || "-._~:/?=+,;@!()*'".contains(ch) => output.push(ch),
            _ => return None,
        }
    }
    Some(output)
}

/// Letters of a label go through the auxiliary file of the engine.
fn is_label_character(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ":-_./+ ".contains(ch)
}

impl<'a> Formula<'a> {
    fn new(source: &'a str) -> Result<Self, String> {
        check_length(source)?;
        Ok(Self {
            rest: source,
            output: String::with_capacity(source.len() * 2),
            pieces: 0,
            repetitions: 1,
            numbered_depth: None,
            display: None,
            infix: None,
            is_for_context: false,
        })
    }

    fn count_piece(&mut self) -> Result<(), String> {
        self.count_pieces(1)
    }

    fn count_pieces(&mut self, pieces: u32) -> Result<(), String> {
        let pieces = pieces.saturating_mul(self.repetitions);
        self.pieces = self.pieces.saturating_add(pieces);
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

    /// What stands in the braces that come next, which holds no others.
    fn plain_group(&mut self) -> Option<&'a str> {
        let rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
        let (content, rest) = rest.strip_prefix('{')?.split_once('}')?;
        self.rest = rest;
        Some(content)
    }

    /// The name after a backslash: letters, or one other character.
    fn name(&mut self) -> Result<&'a str, String> {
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
                .filter(|ch| is_plain_character(*ch) && !"[]'`".contains(*ch))
                .ok_or_else(missing)?;
            self.rest = &self.rest[ch.len_utf8()..];
            // Without braces, an alphabet of ConTeXt goes on to the end, and
            // pdfTeX takes the first byte for the argument. ConTeXt sets a
            // sign in braces after `\mathrel` with other spaces.
            let is_class = matches!(command, "\\mathbin" | "\\mathop" | "\\mathrel");
            let is_kept_apart = self.is_for_context
                && command.starts_with('\\')
                && !(is_class && ch.is_ascii_punctuation());
            if is_kept_apart || !ch.is_ascii() {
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
            let end = rest
                .find(|ch: char| !ch.is_ascii_alphabetic())
                .unwrap_or(rest.len());
            let name = &rest[..end];
            if listed(TEXT_COMMANDS, name).is_some()
                || name == "operatorname"
                || formula_command(name).is_some()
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
        let name = self.name()?;
        if let Some((infix, at)) = self.infix
            && (infix, at) == (name, depth)
        {
            return Ok(Some(End::Infix));
        }
        if let Some(name) = [
            RELATIONS,
            SYMBOLS,
            CONTROL_SYMBOLS,
            FORMULA_SWITCHES,
            SIZE_SWITCHES,
            INFIX_FRACTIONS,
        ]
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
        } else if let Some((name, arguments, repetitions)) = formula_command(name) {
            self.output.push('\\');
            self.output.push_str(name);
            if name == "smash" {
                self.one_of(&["[t]", "[b]"])?;
            }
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
            // These are operators, so that the limits belong to them.
            let is_operator = matches!(
                name,
                "mathop"
                    | "overbrace"
                    | "overbracket"
                    | "overparen"
                    | "underbrace"
                    | "underbracket"
                    | "underparen"
            );
            if is_operator && !self.is_for_context {
                self.limits()?;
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
                ")" => return Ok(Some(End::Parenthesis)),
                "begin" => self.environment(depth)?,
                "left" => self.fence(depth)?,
                "not" => self.negation(depth)?,
                "sp" | "sb" if !self.is_for_context => {
                    self.output.push(if name == "sp" { '^' } else { '_' });
                    self.script(depth)?;
                }
                "above" => {
                    self.output.push_str("\\above");
                    self.bare_distance(name, LENGTH_UNITS)?;
                }
                "overwithdelims" | "atopwithdelims" => {
                    self.output.push('\\');
                    self.output.push_str(name);
                    self.delimiter(name)?;
                    self.delimiter(name)?;
                }
                "buildrel" => self.infix_command(name, "over", 1, depth)?,
                "root" => self.infix_command(name, "of", 4, depth)?,
                "genfrac" => self.general_fraction(depth)?,
                "sideset" => self.side_scripts(depth)?,
                "mspace" => {
                    let distance = self.distance_in_braces(name, MATH_UNITS)?;
                    self.output.push_str(&format!("\\mspace{{{distance}}}"));
                }
                "mkern" => {
                    self.output.push_str("\\mkern");
                    self.bare_distance(name, MATH_UNITS)?;
                }
                "mskip" => {
                    let distance = self.bare_distance_of(name, MATH_UNITS)?;
                    self.output.push_str(&format!("\\mspace{{{distance}}}"));
                }
                "operatorname" | "operatornamewithlimits" => {
                    self.output.push_str("\\operatorname");
                    if name == "operatornamewithlimits" || self.take("*") {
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
                "cline" | "multicolumn" | "hdotsfor" => {
                    return Err(format!("\\{name} that is not at its place in an array"));
                }
                "eqno" | "leqno" => {
                    if (self.numbered_depth, depth) != (Some(0), 0) {
                        return Err(format!(
                            "\\{name} that is not directly in a displayed formula"
                        ));
                    }
                    self.push_command(if name == "eqno" { "eqno" } else { "leqno" })?;
                }
                "intertext" | "displaybreak" => {
                    let is_between_rows = self.numbered_depth == Some(depth)
                        && self
                            .display
                            .is_some_and(|display| DISPLAYS_WITH_TEXT.contains(&display));
                    if !is_between_rows {
                        return Err(format!("\\{name} that is not directly in an align"));
                    }
                    if name == "intertext" {
                        self.text("intertext", depth)?;
                    } else {
                        self.output.push_str("\\displaybreak");
                        self.one_of(&["[0]", "[1]", "[2]", "[3]", "[4]"])?;
                        self.copy_spaces()?;
                    }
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
                "limits" | "nolimits" | "displaylimits" => {
                    return Err(format!("\\{name} without an operator before it"));
                }
                _ if self.command_of_both(name, depth, false)? => {}
                _ => return Err(unsupported_command(name)),
            }
        }
        Ok(None)
    }

    /// An argument in brackets that is one of these, if there is one.
    fn one_of(&mut self, options: &[&str]) -> Result<(), String> {
        self.skip_spaces()?;
        if let Some(option) = options
            .iter()
            .find(|option| self.rest.starts_with(**option))
        {
            self.output.push_str(option);
            self.rest = &self.rest[option.len()..];
        }
        Ok(())
    }

    /// A command that is the same in a formula and in text. Says whether it is
    /// one.
    fn command_of_both(
        &mut self,
        name: &'a str,
        depth: u8,
        is_in_text: bool,
    ) -> Result<bool, String> {
        match name {
            "hspace" | "vspace" => {
                let star = if self.take("*") { "*" } else { "" };
                let distance = self.distance_in_braces(name, LENGTH_UNITS)?;
                self.output
                    .push_str(&format!("\\{name}{star}{{{distance}}}"));
            }
            "kern" => {
                self.output.push_str("\\kern");
                self.bare_distance(name, LENGTH_UNITS)?;
            }
            // Without braces, TeX would take a word such as `plus` after the
            // distance for a part of it.
            "hskip" => {
                let distance = self.bare_distance_of(name, LENGTH_UNITS)?;
                self.output.push_str(&format!("\\hspace{{{distance}}}"));
            }
            "rule" => {
                self.output.push_str("\\rule");
                self.distance_in_brackets(name)?;
                for _ in 0..2 {
                    let distance = self.distance_in_braces(name, LENGTH_UNITS)?;
                    self.output.push_str(&format!("{{{distance}}}"));
                }
            }
            "raisebox" => {
                let distance = self.distance_in_braces(name, LENGTH_UNITS)?;
                self.output.push_str(&format!("\\raisebox{{{distance}}}"));
                if self.distance_in_brackets(name)? {
                    self.distance_in_brackets(name)?;
                }
                self.text_in(name, depth, is_in_text)?;
            }
            "framebox" | "makebox" => {
                self.output.push_str(&format!("\\{name}"));
                if self.distance_in_brackets(name)? {
                    self.one_of(&["[l]", "[c]", "[r]", "[s]"])?;
                }
                self.text_in(name, depth, is_in_text)?;
            }
            "color" => {
                self.output.push_str("\\color");
                self.color(name)?;
                self.copy_spaces()?;
            }
            "textcolor" => {
                self.output.push_str("\\textcolor");
                self.color(name)?;
                self.formula_or_text(name, depth, is_in_text)?;
            }
            "colorbox" | "fcolorbox" => {
                self.output.push_str(&format!("\\{name}"));
                self.color(name)?;
                if name == "fcolorbox" {
                    self.color(name)?;
                }
                self.text_in(name, depth, is_in_text)?;
            }
            "href" => {
                let address = self
                    .plain_group()
                    .and_then(address)
                    .ok_or("\\href without a plain http, https or mailto address")?;
                self.output.push_str(&format!("\\href{{{address}}}"));
                self.formula_or_text(name, depth, is_in_text)?;
            }
            "ref" | "eqref" | "pageref" => {
                let label = self.label_name(name)?;
                self.output.push_str(&format!("\\{name}{{{label}}}"));
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn formula_or_text(&mut self, name: &str, depth: u8, is_text: bool) -> Result<(), String> {
        if is_text {
            self.text_argument(name, depth)
        } else {
            self.argument(&format!("\\{name}"), depth)
        }
    }

    /// An argument that is text. A formula may have to prepare it for all
    /// sizes.
    fn text_in(&mut self, name: &str, depth: u8, is_in_text: bool) -> Result<(), String> {
        let repetitions = if is_in_text { 1 } else { TEXT_REPETITIONS };
        self.repeated(repetitions, |formula| formula.text_argument(name, depth))
    }

    fn color(&mut self, command: &str) -> Result<(), String> {
        let color = self
            .plain_group()
            .and_then(|name| listed(COLORS, name))
            .ok_or_else(|| format!("\\{command} without the name of a basic color"))?;
        self.output.push_str(&format!("{{{color}}}"));
        Ok(())
    }

    fn distance_in_braces(&mut self, command: &str, units: &[&str]) -> Result<String, String> {
        self.plain_group()
            .and_then(|content| whole_distance(content, units))
            .ok_or_else(|| format!("\\{command} without a plain distance in braces"))
    }

    /// Says whether there was one.
    fn distance_in_brackets(&mut self, command: &str) -> Result<bool, String> {
        self.skip_spaces()?;
        let Some(rest) = self.rest.strip_prefix('[') else {
            return Ok(false);
        };
        let (distance, rest) = rest
            .split_once(']')
            .and_then(|(content, rest)| Some((whole_distance(content, LENGTH_UNITS)?, rest)))
            .ok_or_else(|| format!("\\{command} without a plain distance in brackets"))?;
        self.output.push_str(&format!("[{distance}]"));
        self.rest = rest;
        Ok(true)
    }

    fn bare_distance_of(&mut self, command: &str, units: &[&str]) -> Result<String, String> {
        self.skip_spaces()?;
        let (distance, rest) = distance(self.rest, units)
            .ok_or_else(|| format!("\\{command} without a plain distance"))?;
        self.rest = rest;
        // What may follow in a distance that can stretch.
        let next = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
        if matches!(command, "hskip" | "mskip")
            && ["plus", "minus"].iter().any(|word| next.starts_with(word))
        {
            return Err(format!("\\{command} without a plain distance"));
        }
        Ok(distance)
    }

    /// Write a distance without braces. The space ends it for TeX.
    fn bare_distance(&mut self, command: &str, units: &[&str]) -> Result<(), String> {
        let distance = self.bare_distance_of(command, units)?;
        self.output.push_str(&distance);
        self.output.push(' ');
        self.skip_spaces()?;
        Ok(())
    }

    /// `\buildrel a \over b` and `\root 3 \of x`. The first argument is not
    /// written in braces, because it would get more of them each time.
    fn infix_command(
        &mut self,
        name: &str,
        infix: &'static str,
        repetitions: u32,
        depth: u8,
    ) -> Result<(), String> {
        self.output.push('\\');
        self.output.push_str(name);
        self.copy_spaces()?;
        let outer = self.infix.replace((infix, depth + 1));
        let end = self.contents(depth + 1)?;
        self.infix = outer;
        if end != End::Infix {
            return Err(format!("\\{name} without \\{infix}"));
        }
        self.output.push('\\');
        self.output.push_str(infix);
        self.repeated(repetitions, |formula| {
            formula.argument(&format!("\\{name}"), depth)
        })
    }

    /// `\genfrac` with its delimiters, the thickness of its line, its style
    /// and two formulas.
    fn general_fraction(&mut self, depth: u8) -> Result<(), String> {
        let problem = || "\\genfrac with arguments that are not plain".to_owned();
        self.output.push_str("\\genfrac");
        for _ in 0..2 {
            self.skip_spaces()?;
            let in_braces = self.take("{");
            self.skip_spaces()?;
            self.output.push('{');
            if !(in_braces && self.rest.starts_with('}')) {
                self.delimiter("genfrac")?;
                self.skip_spaces()?;
            }
            self.output.push('}');
            if in_braces && !self.take("}") {
                return Err(problem());
            }
        }
        let thickness = self.plain_group().ok_or_else(problem)?;
        let thickness = if thickness.trim_matches(' ').is_empty() {
            String::new()
        } else {
            whole_distance(thickness, LENGTH_UNITS).ok_or_else(problem)?
        };
        let style = self
            .plain_group()
            .filter(|style| matches!(*style, "" | "0" | "1" | "2" | "3"))
            .ok_or_else(problem)?;
        self.output.push_str(&format!("{{{thickness}}}{{{style}}}"));
        self.repeated(2, |formula| {
            (0..2).try_for_each(|_| formula.argument("\\genfrac", depth))
        })
    }

    /// Scripts at the corners of an operator, which must follow them.
    fn side_scripts(&mut self, depth: u8) -> Result<(), String> {
        self.output.push_str("\\sideset");
        for _ in 0..2 {
            self.skip_spaces()?;
            if !self.take("{") {
                return Err("\\sideset without two arguments in braces".to_owned());
            }
            self.group(depth)?;
        }
        self.skip_spaces()?;
        let operator = self
            .rest
            .strip_prefix('\\')
            .map(|rest| {
                let end = rest
                    .find(|ch: char| !ch.is_ascii_alphabetic())
                    .unwrap_or(rest.len());
                rest.split_at(end)
            })
            .and_then(|(name, rest)| Some((listed(OPERATORS, name)?, rest)));
        let Some((operator, rest)) = operator else {
            return Err("\\sideset without an operator after it".to_owned());
        };
        self.rest = rest;
        self.push_command(operator)?;
        self.limits()
    }

    fn limits(&mut self) -> Result<(), String> {
        let names: &[&'static str] = if self.is_for_context {
            &["limits", "nolimits"]
        } else {
            &["limits", "nolimits", "displaylimits"]
        };
        for name in names {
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
        if command == "sqrt" {
            self.root_shifts()?;
        }
        let end = self.repeated(4, |formula| formula.contents(depth + 1))?;
        if end != End::Source {
            return Err(not_simple());
        }
        self.output.push_str("}]");
        self.rest = &rest[1..];
        Ok(true)
    }

    /// `\leftroot{1}` and `\uproot{1}`, which move the index of a root.
    fn root_shifts(&mut self) -> Result<(), String> {
        loop {
            self.skip_spaces()?;
            let Some(name) = ["leftroot", "uproot"].into_iter().find(|name| {
                self.rest
                    .strip_prefix('\\')
                    .and_then(|rest| rest.strip_prefix(name))
                    .is_some_and(|rest| rest.starts_with(['{', ' ']))
            }) else {
                return Ok(());
            };
            self.rest = &self.rest[1 + name.len()..];
            let shift = self
                .plain_group()
                .filter(|shift| {
                    let digits = shift.strip_prefix('-').unwrap_or(shift);
                    matches!(digits.len(), 1 | 2) && digits.bytes().all(|ch| ch.is_ascii_digit())
                })
                .ok_or_else(|| format!("\\{name} without a small number in braces"))?;
            self.output.push_str(&format!("\\{name}{{{shift}}}"));
        }
    }

    /// A line through what comes next: one character, symbol or group.
    fn negation(&mut self, depth: u8) -> Result<(), String> {
        self.output.push_str("\\not");
        self.skip_spaces()?;
        let missing = || "\\not without a relation after it".to_owned();
        if let Some(rest) = self.rest.strip_prefix('\\') {
            self.rest = rest;
            let name = self.name()?;
            let name = listed(RELATIONS, name)
                .or_else(|| listed(SYMBOLS, name).filter(|_| !self.is_for_context))
                .ok_or_else(missing)?;
            return self.push_command(name);
        }
        if !self.is_for_context && self.take("{") {
            return self.group(depth);
        }
        let ch = self
            .rest
            .chars()
            .next()
            .filter(|ch| {
                "=<>".contains(*ch)
                    || !self.is_for_context && is_plain_character(*ch) && !"[]'`".contains(*ch)
            })
            .ok_or_else(missing)?;
        self.rest = &self.rest[ch.len_utf8()..];
        if ch.is_ascii_alphabetic() || !ch.is_ascii() {
            self.output.push_str(&format!("{{{ch}}}"));
        } else {
            self.output.push(ch);
        }
        Ok(())
    }

    fn delimiter(&mut self, command: &str) -> Result<(), String> {
        self.skip_spaces()?;
        for delimiter in DELIMITER_CHARACTERS {
            if self.take(delimiter) {
                self.output.push_str(delimiter);
                return Ok(());
            }
        }
        if !self.is_for_context
            && let Some(ch) = self.rest.chars().next()
            && "⟨⟩⌈⌉⌊⌋‖⟦⟧⟮⟯".contains(ch)
        {
            self.rest = &self.rest[ch.len_utf8()..];
            self.output.push(ch);
            return Ok(());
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
        let label = self.label_name("label")?;
        self.output.push_str(&format!("\\label{{{label}}}"));
        Ok(())
    }

    fn label_name(&mut self, command: &str) -> Result<&'a str, String> {
        self.skip_spaces()?;
        self.plain_group()
            .filter(|label| label.chars().all(is_label_character) && !label.trim().is_empty())
            .ok_or_else(|| format!("\\{command} without a plain name in braces"))
    }

    /// A command whose argument is text, in a formula.
    fn text(&mut self, command: &str, depth: u8) -> Result<(), String> {
        self.output.push('\\');
        self.output.push_str(command);
        self.text_in(command, depth, false)
    }

    fn text_argument(&mut self, command: &str, depth: u8) -> Result<(), String> {
        self.skip_spaces()?;
        if !self.take("{") {
            return Err(format!("\\{command} without an argument in braces"));
        }
        self.text_group(&format!("the text of \\{command}"), depth)
    }

    /// Text whose opening brace has been read.
    fn text_group(&mut self, place: &str, depth: u8) -> Result<(), String> {
        self.output.push('{');
        match self.text_contents(place, depth + 1)? {
            End::Brace => self.output.push('}'),
            End::Cell => return Err(format!("the character '&' in {place}")),
            End::Row => return Err(format!("\\\\ in {place}")),
            End::Environment => return Err(format!("\\end in {place}")),
            end => return Err(end.unexpected()),
        }
        Ok(())
    }

    /// Read text until something ends it, and say what. `place` names it in
    /// messages.
    fn text_contents(&mut self, place: &str, depth: u8) -> Result<End, String> {
        if depth > MAX_GROUP_DEPTH {
            return Err("the formula is nested too deeply".to_owned());
        }
        loop {
            if self.skip_spaces()? {
                self.output.push(' ');
            }
            self.count_piece()?;
            let Some(ch) = self.rest.chars().next() else {
                return Ok(End::Source);
            };
            self.rest = &self.rest[ch.len_utf8()..];
            match ch {
                '}' => return Ok(End::Brace),
                '&' => return Ok(End::Cell),
                '{' => self.text_group(place, depth)?,
                '$' => self.formula_in_text(End::Dollar, place, depth)?,
                '\\' => {
                    if let Some(end) = self.text_command(place, depth)? {
                        return Ok(end);
                    }
                }
                // Two of these mark a hyphen there and do not print.
                '|' if self.is_for_context => {
                    return Err(format!("the character '|' in {place} with context"));
                }
                _ if ch == '~' || is_text_character(ch) => self.output.push(ch),
                _ => return Err(format!("the character {ch:?} in {place}")),
            }
        }
    }

    /// A formula in text, until this ends it.
    fn formula_in_text(&mut self, end: End, place: &str, depth: u8) -> Result<(), String> {
        self.output.push('$');
        let start = self.output.len();
        match self.contents(depth + 1)? {
            found if found == end => {}
            // The brace would end the text.
            End::Brace | End::Source => return Err(format!("a single '$' in {place}")),
            found => return Err(found.unexpected()),
        }
        if self.output[start..].trim().is_empty() {
            self.output.truncate(start);
            self.output.push_str("{}");
        }
        self.output.push('$');
        Ok(())
    }

    /// A command in text whose backslash has been read. Some end the text.
    fn text_command(&mut self, place: &str, depth: u8) -> Result<Option<End>, String> {
        let name = self.name()?;
        if let Some(name) = listed(&["{", "}", "%", "&", "#", "_", "$", " "], name) {
            self.push_command(name)?;
            return Ok(None);
        }
        if name == "(" && !self.is_for_context {
            self.formula_in_text(End::Parenthesis, place, depth)?;
            return Ok(None);
        }
        let unsupported = || format!("\\{name} in {place}");
        if self.is_for_context {
            return Err(unsupported());
        }
        if let Some(name) = [TEXT_SYMBOLS, TEXT_SWITCHES, SIZE_SWITCHES]
            .iter()
            .find_map(|list| listed(list, name))
        {
            self.push_command(name)?;
        } else if let Some(name) = listed(TEXT_ACCENTS, name) {
            self.accent(name)?;
        } else if listed(TEXT_COMMANDS, name).is_some() || name == "underline" {
            self.output.push('\\');
            self.output.push_str(name);
            self.text_argument(name, depth)?;
        } else {
            match name {
                "\\" => return Ok(Some(End::Row)),
                "end" => return Ok(Some(End::Environment)),
                "ensuremath" => {
                    self.output.push_str("\\ensuremath");
                    self.argument("\\ensuremath", depth)?;
                }
                "url" => {
                    // It prints a backslash, unlike `\href`.
                    let address = self
                        .plain_group()
                        .filter(|source| !source.contains(['\\', '#']) && address(source).is_some())
                        .ok_or("\\url without a plain http, https or mailto address")?;
                    self.output.push_str(&format!("\\url{{{address}}}"));
                }
                _ if self.command_of_both(name, depth, true)? => {}
                _ => return Err(unsupported()),
            }
        }
        Ok(None)
    }

    /// An accent and the one or two letters under it.
    fn accent(&mut self, accent: &str) -> Result<(), String> {
        let problem = || format!("\\{accent} without a plain letter");
        self.skip_spaces()?;
        let in_braces = self.take("{");
        let letters = if self.take("\\") {
            let name = self.name()?;
            self.skip_spaces()?;
            listed(&["i", "j"], name)
                .map(|name| format!("\\{name}"))
                .ok_or_else(problem)?
        } else {
            let most = if in_braces { 2 } else { 1 };
            let end = self
                .rest
                .find(|ch: char| !ch.is_ascii_alphabetic())
                .unwrap_or(self.rest.len())
                .min(most);
            let (letters, rest) = self.rest.split_at(end);
            self.rest = rest;
            letters.to_owned()
        };
        if in_braces && !self.take("}") || !in_braces && letters.is_empty() {
            return Err(problem());
        }
        self.output.push_str(&format!("\\{accent}{{{letters}}}"));
        Ok(())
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
        if listed(DISPLAY_ENVIRONMENTS, name).is_some() {
            self.display = Some(name);
        }
        self.output.push_str("\\begin{");
        self.output.push_str(name);
        self.output.push('}');
        if matches!(name, "aligned" | "alignedat" | "array" | "gathered") {
            self.vertical_position()?;
        }
        let mut columns = Columns::default();
        match name {
            "array" | "subarray" => {
                self.skip_spaces()?;
                if !self.take("{") {
                    return Err("array without columns".to_owned());
                }
                columns = self.columns(depth + 1)?;
                self.output.push_str(&format!("{{{}}}", columns.output));
            }
            "alignat" | "alignat*" | "alignedat" => self.column_count(name)?,
            _ => {}
        }
        // TeX typesets these once to measure them.
        let is_measured = matches!(name, "aligned" | "alignedat" | "gathered" | "split")
            || listed(DISPLAY_ENVIRONMENTS, name).is_some();
        let repetitions = if is_measured { 2 } else { 1 };
        self.repeated(repetitions, |formula| formula.rows(name, &columns, depth))?;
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
            .plain_group()
            .filter(|count| small_number(count).is_some())
            .ok_or_else(|| format!("{name} without a number of columns"))?;
        self.output.push_str(&format!("{{{count}}}"));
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

    /// The columns of an array, whose opening brace has been read.
    fn columns(&mut self, depth: u8) -> Result<Columns, String> {
        if depth > MAX_GROUP_DEPTH {
            return Err("the formula is nested too deeply".to_owned());
        }
        let problem = || "array with columns other than l, c, r, p, @, * and |".to_owned();
        let mut columns = Columns::default();
        loop {
            self.skip_spaces()?;
            let Some(column) = self.rest.chars().next() else {
                return Err(End::Source.unexpected());
            };
            self.rest = &self.rest[column.len_utf8()..];
            match column {
                '}' => return Ok(columns),
                'l' | 'c' | 'r' => {
                    columns.output.push(column);
                    columns.are_text.push(false);
                }
                '|' => columns.output.push('|'),
                'p' => {
                    let width = self.distance_in_braces("begin{array} with p", LENGTH_UNITS)?;
                    columns.output.push_str(&format!("p{{{width}}}"));
                    columns.are_text.push(true);
                }
                // What stands between two columns in every row.
                '@' => {
                    self.skip_spaces()?;
                    if !self.take("{") {
                        return Err(problem());
                    }
                    let outer = std::mem::take(&mut self.output);
                    let before = self.pieces;
                    self.expect(End::Brace, depth)?;
                    let between = std::mem::replace(&mut self.output, outer);
                    columns.output.push_str(&format!("@{{{between}}}"));
                    columns.pieces_between = columns
                        .pieces_between
                        .saturating_add((self.pieces - before) / self.repetitions);
                }
                // TeX repeats these columns. They are written out.
                '*' => {
                    self.skip_spaces()?;
                    let count = match self.rest.bytes().next() {
                        Some(digit) if digit.is_ascii_digit() => {
                            let (digit, rest) = self.rest.split_at(1);
                            self.rest = rest;
                            Some(digit)
                        }
                        _ => self.plain_group(),
                    };
                    let count = count.and_then(small_number).ok_or_else(problem)?;
                    self.skip_spaces()?;
                    if !self.take("{") {
                        // One column can stand without braces.
                        let column = self.rest.chars().next().filter(|ch| "lcr|".contains(*ch));
                        let column = column.ok_or_else(problem)?;
                        self.rest = &self.rest[1..];
                        for _ in 0..count {
                            columns.output.push(column);
                            if column != '|' {
                                columns.are_text.push(false);
                            }
                        }
                        columns.check()?;
                        continue;
                    }
                    let repeated = self.columns(depth + 1)?;
                    for _ in 0..count {
                        columns.output.push_str(&repeated.output);
                        columns.are_text.extend(&repeated.are_text);
                        columns.pieces_between = columns
                            .pieces_between
                            .saturating_add(repeated.pieces_between);
                        columns.check()?;
                    }
                }
                _ => return Err(problem()),
            }
            columns.check()?;
        }
    }

    fn rows(&mut self, environment: &str, columns: &Columns, depth: u8) -> Result<(), String> {
        self.row_start(environment)?;
        let mut column = 0;
        loop {
            if listed(ARRAYS, environment).is_some() {
                column += self.wide_cell(environment, depth)?;
            }
            let is_text = columns.are_text.get(column) == Some(&true);
            let end = if is_text {
                self.text_contents("a column of text", depth + 1)?
            } else {
                self.contents(depth + 1)?
            };
            match end {
                End::Cell => {
                    self.output.push_str("& ");
                    self.skip_spaces()?;
                    column += 1;
                }
                End::Row => {
                    self.count_pieces(columns.pieces_between)?;
                    column = 0;
                    self.row_end(environment)?;
                }
                End::Environment => return Ok(()),
                end => return Err(end.unexpected()),
            }
        }
    }

    /// A cell that goes over several columns. Says how many more than one.
    fn wide_cell(&mut self, environment: &str, depth: u8) -> Result<usize, String> {
        let Some(name) = ["multicolumn", "hdotsfor"]
            .into_iter()
            .find(|name| self.starts_with_command(name))
        else {
            return Ok(0);
        };
        self.rest = &self.rest[1 + name.len()..];
        self.output.push_str(&format!("\\{name}"));
        if name == "hdotsfor" {
            self.one_of(&["[1]", "[2]", "[3]", "[4]", "[5]"])?;
        }
        let problem = || format!("\\{name} without a small number of columns");
        let count = self
            .plain_group()
            .and_then(small_number)
            .ok_or_else(problem)?;
        if count == 0 || count > MAX_ARRAY_COLUMNS {
            return Err(problem());
        }
        self.output.push_str(&format!("{{{count}}}"));
        if name == "multicolumn" {
            self.skip_spaces()?;
            let columns = if self.take("{") {
                self.columns(depth + 1)?
            } else {
                Columns::default()
            };
            self.output.push_str(&format!("{{{}}}", columns.output));
            self.count_pieces(columns.pieces_between)?;
            self.skip_spaces()?;
            if columns.are_text.len() != 1 || !self.take("{") {
                return Err(format!("\\multicolumn in {environment} without one column"));
            }
            if columns.are_text[0] {
                self.text_group("a column of text", depth)?;
            } else {
                self.group(depth)?;
            }
        }
        Ok(count - 1)
    }

    fn starts_with_command(&self, name: &str) -> bool {
        self.rest
            .strip_prefix('\\')
            .and_then(|rest| rest.strip_prefix(name))
            .is_some_and(|rest| !rest.starts_with(|ch: char| ch.is_ascii_alphabetic()))
    }

    /// What follows the `\\` after a row: perhaps a star, which forbids a page
    /// break, and a distance.
    fn row_end(&mut self, environment: &str) -> Result<(), String> {
        self.output.push_str("\\\\");
        if self.take("*") {
            self.output.push('*');
        }
        let is_after_space = self.skip_spaces()?;
        if (!is_after_space || listed(DISTANCE_AFTER_SPACE, environment).is_some())
            && let Some(rest) = self.rest.strip_prefix('[')
        {
            let (distance, rest) = rest
                .split_once(']')
                .and_then(|(content, rest)| Some((whole_distance(content, LENGTH_UNITS)?, rest)))
                .ok_or("\\\\ before a [ that starts no distance")?;
            self.output.push_str(&format!("[{distance}]"));
            self.rest = rest;
        }
        self.output.push(' ');
        self.row_start(environment)
    }

    /// Lines over a row. `\\` and `\begin` would take a bracket or a star at
    /// its start for an argument, so that it is written behind or in braces.
    fn row_start(&mut self, environment: &str) -> Result<(), String> {
        self.skip_spaces()?;
        while listed(ARRAYS, environment).is_some() {
            if self.starts_with_command("hline") {
                self.rest = &self.rest["\\hline".len()..];
                self.push_command("hline")?;
            } else if self.starts_with_command("cline") {
                self.rest = &self.rest["\\cline".len()..];
                let (first, last) = self
                    .plain_group()
                    .and_then(|columns| columns.split_once('-'))
                    .and_then(|(first, last)| Some((small_number(first)?, small_number(last)?)))
                    .filter(|(first, last)| {
                        (1..=MAX_ARRAY_COLUMNS).contains(last) && (1..=*last).contains(first)
                    })
                    .ok_or("\\cline without two columns")?;
                self.output.push_str(&format!("\\cline{{{first}-{last}}}"));
                self.skip_spaces()?;
            } else {
                break;
            }
        }
        if self.rest.starts_with('[') {
            self.output.push_str("{}");
        } else if environment != "line" && self.take("*") {
            self.count_piece()?;
            self.output.push_str("{*}");
        }
        Ok(())
    }
}

impl Columns {
    fn check(&self) -> Result<(), String> {
        if self.are_text.len() > MAX_ARRAY_COLUMNS || self.output.len() > MAX_COLUMNS_BYTES {
            return Err("array with too many columns".to_owned());
        }
        Ok(())
    }
}

/// A number of one or two digits.
fn small_number(text: &str) -> Option<usize> {
    let is_small = matches!(text.len(), 1 | 2) && text.bytes().all(|byte| byte.is_ascii_digit());
    is_small.then(|| text.parse().ok())?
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
            (r"{\rm d}x + {a \over b}", r"{\rm d}x + {a \over b}"),
            (r"a \overwithdelims[] b", r"a \overwithdelims[] b"),
            (r"{a \above 1pt b}", r"{a \above1pt b}"),
            (
                r"a\hspace{ +.5 em}b\hspace*{1.cm}",
                r"a\hspace{0.5em}b\hspace*{1cm}",
            ),
            (r"a\kern-.5emb\mkern 3mu c", r"a\kern-0.5em b\mkern3mu c"),
            (r"a\hskip1em b\mskip5mub", r"a\hspace{1em} b\mspace{5mu}b"),
            (
                r"\color{red}x \textcolor{blue}y",
                r"\color{red}x \textcolor{blue}y",
            ),
            (r"\colorbox{red}{a $x$}", r"\colorbox{red}{a $x$}"),
            (
                r"\href{http://a.b/?c&d#e_f\%20}{x}",
                r"\href{http://a.b/?c\&d\#e_f\%20}{x}",
            ),
            (
                r"\text{\url{http://a.b/?c&d_e}}",
                r"\text{\url{http://a.b/?c&d_e}}",
            ),
            (r"\ref{a} \eqref{eq:b}", r"\ref{a} \eqref{eq:b}"),
            (r"\rule[-1ex]{1em}{.4pt}", r"\rule[-1ex]{1em}{0.4pt}"),
            (r"\raisebox{1pt}[2pt]{a}", r"\raisebox{1pt}[2pt]{a}"),
            (r"\framebox[2em][l]{a}", r"\framebox[2em][l]{a}"),
            (r"\genfrac(){0pt}{}ab", r"\genfrac{(}{)}{0pt}{}ab"),
            (r"\genfrac{}{\}}{}{1}{a}b", r"\genfrac{}{\}}{}{1}{a}b"),
            (r"\sideset{_a}{'}\sum_i", r"\sideset{_a}{'}\sum_i"),
            (
                r"x \buildrel \rm def \over = y",
                r"x \buildrel \rm def \over = y",
            ),
            (r"\root 3 \of {x}", r"\root 3 \of {x}"),
            (
                r"\sqrt[\leftroot{-1}\uproot{2}\beta]{k}",
                r"\sqrt[{\leftroot{-1}\uproot{2}\beta}]{k}",
            ),
            (r"\mathop{x}\limits_a", r"\mathop{x}\limits_a"),
            (r"\mathrel{\mathop:}=", r"\mathrel{\mathop:}="),
            (r"\not a \not{=} \not\alpha", r"\not{a} \not{=} \not\alpha"),
            (r"x\sp2\sb{i}", r"x^2_{i}"),
            (r"x^α ≤ \frac π2", r"x^{α} ≤ \frac {π}2"),
            (r"\left⟨x\right⟩", r"\left⟨x\right⟩"),
            (r"\mathscr A \symbf{x}", r"\mathscr A \symbf{x}"),
            (r"a \\[2pt] b \\ *c \\* d", r"a \\[2pt] b \\ *c \\* d"),
            (
                r"\text{a {\bf b} \emph{c $x$ \textbf{d}}}",
                r"\text{a {\bf b} \emph{c $x$ \textbf{d}}}",
            ),
            (
                r#"\text{\'e \"{o} \^\i \c c\~{}}"#,
                r#"\text{\'{e} \"{o} \^{\i}\c{c}\~{}}"#,
            ),
            (
                r"\text{\(x\) \ensuremath\alpha}",
                r"\text{$x$ \ensuremath{\alpha}}",
            ),
            (r"\text{5 €, 10 °C}", r"\text{5 €, 10 °C}"),
            (
                r"\begin{array}{@{}l@{\,}p{2 cm}|}x^2&if $x$ \\ [2pt]y&no\end{array}",
                r"\begin{array}{@{}l@{\,}p{2cm}|}x^2& if $x$ \\[2pt] y& no\end{array}",
            ),
            (
                r"\begin{array}{*{2}{c|}*2r}\cline{1-2}a\end{array}",
                r"\begin{array}{c|c|rr}\cline{1-2}a\end{array}",
            ),
            (
                r"\begin{array}{cc}\multicolumn{2}{|c|}{a}\\b&c\end{array}",
                r"\begin{array}{cc}\multicolumn{2}{|c|}{a}\\ b& c\end{array}",
            ),
            (
                r"\begin{matrix}[a]&b\\ [c]\\ *d\\\hdotsfor{2}\end{matrix}",
                r"\begin{matrix}{}[a]& b\\ {}[c]\\ {*}d\\ \hdotsfor{2}\end{matrix}",
            ),
            (r"\begin{align}a\end{align}", r"\begin{align}a\end{align}"),
            ("a % note\n  + b", "a + b"),
            (r"\newcommand{\R}{\mathbb{R}}x\in\R^n", r"x\in\mathbb{R}^n"),
            (r"\def\half{\frac12}\sqrt\half x", r"\sqrt{\frac12}x"),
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
                r"x\begin{align}x\end{align}",
                "align that is not a displayed formula of its own",
            ),
            (
                r"\begin{document}x\end{document}",
                "document is not a supported",
            ),
            (r"\begin{array}{m{1cm}}x\end{array}", "array with columns"),
            (r"\begin{array}{>{\bf}c}x\end{array}", "array with columns"),
            (r"\begin{array}{p{\input}}x\end{array}", "a plain distance"),
            (r"\begin{array}{@{\input}c}x\end{array}", r"\input is not"),
            (r"\begin{array}{*{99}{c}}x\end{array}", "too many columns"),
            (
                r"\begin{array}{*{99}{*{99}{*{99}{|}}}}x\end{array}",
                "too many columns",
            ),
            (
                r"\begin{array}{p{1cm}}x^2\end{array}",
                "the character '^' in a column",
            ),
            (
                r"\begin{array}{c}x&\multicolumn{0}{c}{y}\end{array}",
                "small number",
            ),
            (
                r"\begin{array}{c}\multicolumn{2}{cc}{y}\end{array}",
                "one column",
            ),
            (
                r"\begin{array}{c}x\multicolumn{2}{c}{y}\end{array}",
                "at its place",
            ),
            (r"\begin{array}{c}\cline{1}x\end{array}", r"\cline without"),
            (r"\begin{array}{c}a\\ [b]\end{array}", "starts no distance"),
            (r"\begin{array}x\end{array}", "array without columns"),
            (
                r"\begin{matrix}x\end{pmatrix}",
                r"\begin{matrix} with another \end",
            ),
            (
                r"\begin{smallmatrix}\hline x\end{smallmatrix}",
                r"\hline that does not",
            ),
            (
                r"\begin{array}{c}x\hline\end{array}",
                r"\hline that does not",
            ),
            (
                r"\begin{alignedat}{x}a\end{alignedat}",
                "a number of columns",
            ),
            (r"\substack{a & b}", "& outside"),
            (r"\substack{a \\[1] b}", "starts no distance"),
            (
                r"\begin{matrix}a \\[\input{x}] b\end{matrix}",
                "starts no distance",
            ),
            (
                r"\begin{matrix}a \\*[2pt\input] b\end{matrix}",
                "starts no distance",
            ),
            (r"a \\ [\input] b", "starts no distance"),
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
            (r"\not'", r"\not without a relation"),
            (r"\hspace{\textwidth}", "a plain distance"),
            (r"\hspace{1em plus 1fill}", "a plain distance"),
            (r"\hskip1em plus 1fill", "a plain distance"),
            (r"\kern\input", "a plain distance"),
            (r"\kern1mu", "a plain distance"),
            (r"\rule{1em}{\input{x}}", "a plain distance"),
            (r"\color{red!50}x", "a basic color"),
            (r"\color[rgb]{1,0,0}x", "a basic color"),
            (r"\textcolor{\input{x}}{y}", "a basic color"),
            (r"\href{run:calc}{x}", r"\href without a plain"),
            (r"\href{file:///etc/passwd}{x}", r"\href without a plain"),
            (r"\href{http://a.b/\input}{x}", r"\href without a plain"),
            (r"\href{http://a.b/^^5c}{x}", r"\href without a plain"),
            (r"\href{http://a.b}{\input{x}}", r"\input is not"),
            (r"\url{http://a.b}", r"\url is not"),
            (r"\text{\url{file:///x}}", r"\url without a plain"),
            (r"\text{\url{http://a.b/\%}}", r"\url without a plain"),
            (r"\eqref{\input}", "a plain name"),
            (r"\hbox to 1em{x}", "an argument in braces"),
            (r"\genfrac{x}{)}{}{}ab", "a supported delimiter"),
            (r"\genfrac(){\input}{}ab", "not plain"),
            (r"\genfrac(){}{4}ab", "not plain"),
            (r"\sideset{}{'}x", "an operator after it"),
            (r"\buildrel a b", r"\buildrel without \over"),
            (r"\buildrel {a \over} b", r"\buildrel without \over"),
            (r"\sqrt[\uproot{\input}]{x}", "a small number"),
            (r"\eqno(1)", "not directly in a displayed"),
            (r"\intertext{x}", "not directly in an align"),
            (r"\text{a & b}", "'&' in the text"),
            (r"\text{a \\ b}", r"\\ in the text"),
            (r"\text{a \end{matrix} b}", r"\end in the text"),
            (r"\text{\(x$}", "the character '$'"),
            (r"\text{$x\)}", r"\) is not"),
            (r"\text{\alpha}", r"\alpha in the text"),
            (r"\text{\'\input}", "a plain letter"),
            (r"\text{\'{abc}}", "a plain letter"),
            (r"\gdef\q{x}\q", r"\gdef is not"),
            (r"\def\q{\input{x}}\q", r"\input is not"),
            (r"\def\q{\q}\q", "too long"),
            (r"\let\q\input \q{x}", r"\input is not"),
            ("x % a\n\n y", "a blank line"),
            ("{x", "without its end"),
            ("x}", "closing brace"),
            ("x_", "a subscript or superscript without"),
            ("x^^2", "a subscript or superscript without"),
            ("x^^5cinput", "a subscript or superscript without"),
            ("x & y", "& outside"),
            (r"{x \\ y}", r"\\ outside"),
            (r"\begin{matrix}{a & b}\end{matrix}", "& outside"),
            (r"\begin{matrix}\frac{a \\ b}{c}\end{matrix}", r"\\ outside"),
            ("x $ y", "the character '$'"),
            ("x # y", "the character '#'"),
            ("x\n\ny", "a blank line"),
            ("x\u{202e}y", r"the character '\u{202e}'"),
            ("x\u{a0}y", r"the character '\u{a0}'"),
            ("x\u{2028}y", r"the character '\u{2028}'"),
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
                r"\begin{align*}a\\\intertext{b \emph{c}}[d]\displaybreak[1]\end{align*}",
                r"\begin{align*}a\\ \intertext{b \emph{c}}[d]\displaybreak[1]\end{align*}",
            ),
            (
                r"\begin{align*}[a]&=b\\ [c]&\end{align*}",
                r"\begin{align*}{}[a]& =b\\ {}[c]& \end{align*}",
            ),
            (r"a = b \\ c = d \tag{\bf 1}", r"a = b \\ c = d \tag{\bf 1}"),
            (r"x \eqno(1)", r"x \eqno(1)"),
            (
                "\\begin{align} % a\na % b\n\\end{align}",
                r"\begin{align}a \end{align}",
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
            (
                r"\begin{equation}a\intertext{b}\end{equation}",
                "directly in an align",
            ),
            (
                r"\begin{align}\def\q{x}\q\end{align}",
                "inside of an environment",
            ),
            ("% a\n\\begin{align}x\\end{align}", "of its own"),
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
            r"\def\q{x}\begin{align}\q\end{align}\input{a}",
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
            (r"\color{red}{", "}"),
            (r"\href{http://a.b}{", "}"),
            (r"\text{{", "}}"),
            (r"\begin{array}{c@{", "}c}a&b\\end{array}"),
            (r"\begin{array}{c}\multicolumn{2}{c}{", r"}\end{array}"),
        ] {
            let depth = if open == r"\text{{" { 1 } else { 16 };
            assert!(nested(open, close, depth).is_ok(), "{open}");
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
            (r"\pmb{", "}"),
            (r"\overunderset{a}{b}{", "}"),
            (r"\raisebox{1pt}{$", "$}"),
            (r"\colorbox{red}{$", "$}"),
            (r"\root 3 \of{", "}"),
        ] {
            assert!(nested(open, close, 4).is_ok(), "{open}");
            assert!(
                nested(open, close, 20).unwrap_err().contains("too complex"),
                "{open}"
            );
        }
        assert!(inline(&"x".repeat(MAX_SOURCE_BYTES + 1)).is_err());
        // What stands between two columns is typeset again in each row.
        let between = format!(r"\begin{{array}}{{c@{{{}}}c}}", "x".repeat(4_000));
        let rows = |count| format!("{between}{}\\end{{array}}", r"a\\".repeat(count));
        assert!(inline(&rows(10)).is_ok());
        assert!(inline(&rows(1_000)).unwrap_err().contains("too complex"));
    }

    /// A formula may be long, but what is done for it must not grow faster
    /// than its length. Nothing here comes near this time.
    #[test]
    fn repeated_input_takes_linear_time() {
        let start = std::time::Instant::now();
        for part in [
            "%\n",
            "x%\n",
            "\\a%\n",
            "\\",
            "\\\\",
            "\\def",
            "\\def\\q",
            "\\def\\q{",
            "\\def\\q{}",
            "\\def\\q{\\q}\\q",
            "{\\def\\q{}",
            "{\\def\\q{}}",
            "\\let\\q=",
            "\\let\\q\\q",
            "#1",
            "\\kern",
            "\\kern1em",
            "\\color{",
            "\\color{red}",
            "\\href{",
            "\\href{http://a.b}x",
            "\\rule[",
            "\\rule{1em}{1em}",
            "\\begin{array}{",
            "@{",
            "*9{",
            "*9{c",
            "\\text{",
            "\\text{\\'",
            "\\text{\\(",
            "\\buildrel",
            "\\root",
            "\\genfrac{",
            "\\sideset{",
            "\\over ",
            "\\bf ",
            "\\\\[",
            "\\ref{a}",
            "\\sqrt[",
            "x^\\",
            "x^\\text{a}",
            "α",
            "x^α",
        ] {
            for before in ["", "\\def\\q{x}\\q", "\\newcommand\\q[1][x]{#1}"] {
                let source = format!(
                    "{before}{}",
                    part.repeat((MAX_SOURCE_BYTES - 64) / part.len())
                );
                for kind in [MathType::InlineMath, MathType::DisplayMath] {
                    let _ = serialized(kind, &source);
                    let _ = serialized_for_context(kind, &source);
                }
            }
        }
        assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
    }

    /// What a place in a formula holds, for the check below.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Mode {
        /// Text or, in text, a formula in braces, up to where this many braces
        /// are open.
        Text(i32),
        Braced(i32),
        /// A formula between `$`, in this many environments.
        Formula(usize),
    }

    fn take_group<'s>(rest: &mut &'s str) -> &'s str {
        let content = rest.strip_prefix('{').expect("a group");
        let (content, after) = content.split_once('}').expect("its end");
        *rest = after;
        content
    }

    /// What stands in the first braces, with the braces in them.
    fn balanced_group(text: &str) -> &str {
        let start = text.find('{').unwrap_or(text.len());
        let mut depth = 0;
        let end = text[start..].char_indices().find(|&(at, ch)| {
            let is_escaped = text[..start + at].ends_with('\\');
            match ch {
                '{' if !is_escaped => depth += 1,
                '}' if !is_escaped => depth -= 1,
                _ => {}
            }
            depth == 0
        });
        &text[start..end.map_or(text.len(), |(at, _)| start + at)]
    }

    /// A distance, without the code above.
    fn assert_distance(text: &str) {
        let digits = text.trim_start_matches('-');
        let unit = digits.trim_start_matches(|ch: char| ch.is_ascii_digit() || ch == '.');
        assert!(text.len() - digits.len() <= 1, "{text:?}");
        assert!(
            digits.starts_with(|ch: char| ch.is_ascii_digit()),
            "{text:?}"
        );
        assert!(
            [
                "bp", "cc", "cm", "dd", "em", "ex", "in", "mm", "mu", "pc", "pt", "sp"
            ]
            .contains(&unit),
            "{text:?}"
        );
    }

    /// Check a formula that the serializer wrote without its own parser: every
    /// control sequence is known where it stands, what follows it holds no
    /// more than a name, number or address, nothing else is special to TeX and
    /// the braces are balanced.
    fn check_output(kind: MathType, output: &str) {
        const STRUCTURE: &[&str] = &[
            "\\",
            "above",
            "atopwithdelims",
            "begin",
            "buildrel",
            "cline",
            "displaybreak",
            "displaylimits",
            "end",
            "eqno",
            "genfrac",
            "hdotsfor",
            "hline",
            "intertext",
            "label",
            "left",
            "leftroot",
            "leqno",
            "limits",
            "middle",
            "mkern",
            "mspace",
            "multicolumn",
            "nolimits",
            "nonumber",
            "not",
            "notag",
            "of",
            "operatorname",
            "overwithdelims",
            "right",
            "root",
            "sideset",
            "sqrt",
            "substack",
            "tag",
            "uproot",
        ];
        const BOTH: &[&str] = &[
            "color",
            "colorbox",
            "eqref",
            "fcolorbox",
            "framebox",
            "href",
            "hspace",
            "kern",
            "makebox",
            "pageref",
            "raisebox",
            "ref",
            "rule",
            "textcolor",
            "vspace",
        ];
        let is_known = |name: &str, is_text: bool| {
            let lists: &[&[&str]] = if is_text {
                &[
                    TEXT_COMMANDS,
                    TEXT_SYMBOLS,
                    TEXT_SWITCHES,
                    SIZE_SWITCHES,
                    TEXT_ACCENTS,
                    BOTH,
                    &[
                        "{",
                        "}",
                        "%",
                        "&",
                        "#",
                        "_",
                        "$",
                        " ",
                        "ensuremath",
                        "underline",
                        "url",
                    ],
                ]
            } else {
                &[
                    RELATIONS,
                    SYMBOLS,
                    OPERATORS,
                    CONTROL_SYMBOLS,
                    DELIMITERS,
                    DELIMITER_SIZES,
                    TEXT_COMMANDS,
                    FORMULA_SWITCHES,
                    SIZE_SWITCHES,
                    INFIX_FRACTIONS,
                    UNICODE_MATH_COMMANDS,
                    BOTH,
                    STRUCTURE,
                ]
            };
            lists.iter().any(|list| list.contains(&name))
                || !is_text && COMMANDS.iter().any(|(command, ..)| *command == name)
        };
        let mut braces = 0;
        let mut modes: Vec<Mode> = Vec::new();
        let mut substacks = Vec::new();
        // Each with whether a column of it holds text.
        let mut environments: Vec<(&str, bool)> = Vec::new();
        let mut rest = output;
        while let Some(ch) = rest.chars().next() {
            rest = &rest[ch.len_utf8()..];
            let is_in_text_cell = environments.last().is_some_and(|(_, has_text)| *has_text);
            let is_text = matches!(modes.last(), Some(Mode::Text(_)));
            match ch {
                '\\' => {
                    let letters = rest
                        .find(|ch: char| !ch.is_ascii_alphabetic())
                        .unwrap_or(rest.len());
                    let end = letters.max(1);
                    let name = &rest[..end];
                    assert!(
                        is_known(name, is_text) || is_in_text_cell && is_known(name, true),
                        "\\{name} in {output:?}"
                    );
                    rest = &rest[end..];
                    match name {
                        "begin" | "end" => {
                            let environment = take_group(&mut rest);
                            let is_display = DISPLAY_ENVIRONMENTS.contains(&environment);
                            assert!(
                                is_display && (environments.is_empty() || name == "end")
                                    || ENVIRONMENTS.contains(&environment),
                                "{output:?}"
                            );
                            if name == "begin" {
                                let columns = balanced_group(rest);
                                let has_text = environment == "array" && columns.contains("p{");
                                environments.push((environment, has_text));
                            } else {
                                let open = environments.pop().map(|(name, _)| name);
                                assert_eq!(open, Some(environment), "{output:?}");
                            }
                        }
                        "label" | "ref" | "eqref" | "pageref" => {
                            assert!(take_group(&mut rest).chars().all(is_label_character));
                        }
                        "hspace" | "vspace" | "mspace" => {
                            rest = rest.strip_prefix('*').unwrap_or(rest);
                            assert_distance(take_group(&mut rest));
                        }
                        "kern" | "mkern" | "above" => {
                            let (distance, after) = rest.split_once(' ').unwrap();
                            assert_distance(distance);
                            rest = after;
                        }
                        "color" | "textcolor" | "colorbox" => {
                            assert!(COLORS.contains(&take_group(&mut rest)), "{output:?}");
                        }
                        "fcolorbox" => {
                            for _ in 0..2 {
                                assert!(COLORS.contains(&take_group(&mut rest)), "{output:?}");
                            }
                        }
                        "href" | "url" => {
                            let address = take_group(&mut rest);
                            assert!(
                                ["http://", "https://", "mailto:"]
                                    .iter()
                                    .any(|scheme| address.starts_with(scheme)),
                                "{output:?}"
                            );
                            let plain = ["\\#", "\\%", "\\&", "\\_"]
                                .iter()
                                .fold(address.to_owned(), |text, escaped| {
                                    text.replace(escaped, "")
                                });
                            let is_plain = |ch: char| {
                                ch.is_ascii_graphic() && !r##"\{}%#^"<>`$|[]"##.contains(ch)
                            };
                            assert!(plain.chars().all(is_plain), "{output:?}");
                            assert!(name == "href" || plain == address, "{output:?}");
                        }
                        "rule" | "raisebox" | "framebox" | "makebox" => {
                            if name == "raisebox" {
                                assert_distance(take_group(&mut rest));
                            }
                            while let Some(option) = rest.strip_prefix('[') {
                                let (option, after) = option.split_once(']').unwrap();
                                if !["l", "c", "r", "s"].contains(&option) {
                                    assert_distance(option);
                                }
                                rest = after;
                            }
                            if name == "rule" {
                                assert_distance(take_group(&mut rest));
                                assert_distance(take_group(&mut rest));
                            }
                        }
                        "cline" | "hdotsfor" | "leftroot" | "uproot" => {
                            if let Some(option) = rest.strip_prefix('[') {
                                rest = &option[2..];
                            }
                            let numbers = take_group(&mut rest);
                            assert!(
                                numbers.len() <= 5
                                    && numbers.chars().all(|ch| ch.is_ascii_digit() || ch == '-'),
                                "{output:?}"
                            );
                        }
                        "multicolumn" => {
                            assert!(take_group(&mut rest).parse::<u8>().is_ok());
                            assert!(rest.starts_with('{'));
                            // A cell of text is checked like a column of it.
                            if balanced_group(rest).contains("p{")
                                && let Some((_, has_text)) = environments.last_mut()
                            {
                                *has_text = true;
                            }
                        }
                        "ensuremath" if is_text => modes.push(Mode::Braced(braces)),
                        "substack" => substacks.push(braces),
                        "\\" => {
                            assert!(
                                !environments.is_empty() || !substacks.is_empty() || braces == 0,
                                "{output:?}"
                            );
                            rest = rest.strip_prefix('*').unwrap_or(rest);
                            if let Some(option) = rest.strip_prefix('[') {
                                let (distance, after) = option.split_once(']').unwrap();
                                assert_distance(distance);
                                rest = after;
                            } else {
                                assert!(!rest.trim_start().starts_with('['), "{output:?}");
                            }
                        }
                        _ => {}
                    }
                    let has_text = TEXT_COMMANDS.contains(&name)
                        || name == "underline" && is_text
                        || [
                            "colorbox",
                            "fcolorbox",
                            "framebox",
                            "intertext",
                            "makebox",
                            "raisebox",
                            "tag",
                        ]
                        .contains(&name);
                    if has_text {
                        rest = rest.strip_prefix('*').unwrap_or(rest);
                        assert!(rest.starts_with('{'), "{output:?}");
                        modes.push(Mode::Text(braces));
                    }
                }
                '{' => braces += 1,
                '}' => {
                    braces -= 1;
                    assert!(braces >= 0, "{output:?}");
                    if matches!(modes.last(), Some(Mode::Text(at) | Mode::Braced(at)) if *at == braces)
                    {
                        modes.pop();
                    }
                    if substacks.last() == Some(&braces) {
                        substacks.pop();
                    }
                }
                // A formula may only start in a text and end in that formula.
                '$' => {
                    if modes.last() == Some(&Mode::Formula(environments.len())) {
                        modes.pop();
                    } else {
                        assert!(is_text || is_in_text_cell, "{output:?}");
                        assert!(!rest.starts_with('$'), "{output:?}");
                        modes.push(Mode::Formula(environments.len()));
                    }
                }
                '^' | '_' => assert!(
                    rest.trim_start_matches(' ')
                        .starts_with(|ch: char| ch.is_ascii_alphanumeric()
                            || "{+-*/=.,:;!?()<>|\"@".contains(ch)),
                    "{output:?}"
                ),
                '&' => assert!(!environments.is_empty(), "{output:?}"),
                _ => assert!(
                    !"%#".contains(ch)
                        && !ch.is_control()
                        && !('\u{2028}'..='\u{202f}').contains(&ch)
                        && !('\u{2060}'..='\u{206f}').contains(&ch)
                        && !"\u{a0}\u{ad}\u{200b}\u{200c}\u{200d}\u{200e}\u{200f}\u{feff}"
                            .contains(ch),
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
            "AtBeginDocument",
            "ExplSyntaxOn",
            "IfFileExists",
            "InputIfFileExists",
            "RequirePackage",
            "XeTeXpdffile",
            "XeTeXpicfile",
            "afterassignment",
            "aftergroup",
            "batchmode",
            "begingroup",
            "bibliography",
            "box",
            "catcode",
            "char",
            "chardef",
            "closein",
            "closeout",
            "copy",
            "count",
            "cr",
            "csname",
            "ctxlua",
            "def",
            "dimen",
            "directlua",
            "discretionary",
            "edef",
            "endcsname",
            "endgroup",
            "endinput",
            "errmessage",
            "errorstopmode",
            "everycr",
            "everymath",
            "everypar",
            "expandafter",
            "font",
            "footnote",
            "futurelet",
            "gdef",
            "global",
            "halign",
            "hrule",
            "hypertarget",
            "immediate",
            "include",
            "includegraphics",
            "input",
            "insert",
            "jobname",
            "latelua",
            "let",
            "long",
            "loop",
            "lowercase",
            "lstinputlisting",
            "luaexec",
            "mathaccent",
            "mathchar",
            "mathcode",
            "meaning",
            "message",
            "newcommand",
            "newlabel",
            "newread",
            "newwrite",
            "noalign",
            "noexpand",
            "number",
            "omit",
            "openin",
            "openout",
            "outer",
            "par",
            "parbox",
            "pdfcatalog",
            "pdffiledump",
            "pdfliteral",
            "pdfobj",
            "pdfximage",
            "primitive",
            "protected",
            "providecommand",
            "radical",
            "read",
            "readline",
            "renewcommand",
            "romannumeral",
            "scantokens",
            "setbox",
            "setlength",
            "shipout",
            "show",
            "span",
            "special",
            "string",
            "symbol",
            "the",
            "toks",
            "unexpanded",
            "unhbox",
            "uppercase",
            "usefont",
            "usepackage",
            "vadjust",
            "vbox",
            "verb",
            "verbatiminput",
            "vrule",
            "write",
            "xdef",
        ];
        for name in forbidden {
            assert!(!is_known_command(name), "{name}");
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
                format!(r"{{\bf \{name} x}}"),
                format!(r"a \over \{name} b"),
                format!(r"\text{{\textbf{{a {{\{name} b}}}}}}"),
                format!(r"\text{{$\{name} x$}}"),
                format!(r"\text{{\'{{\{name}}}}}"),
                format!(r"\href{{http://a.b}}{{\{name} x}}"),
                format!(r"\href{{http://a.b/\{name}}}{{x}}"),
                format!(r"\color{{\{name}}}x"),
                format!(r"\hspace{{\{name}}}x"),
                format!(r"\kern\{name} x"),
                format!(r"\rule{{1em}}{{\{name}}}"),
                format!(r"\raisebox{{1em}}{{\{name}}}"),
                format!(r"\ref{{\{name}}}"),
                format!(r"\genfrac\{name}){{}}{{}}ab"),
                format!(r"\begin{{array}}{{@{{\{name}}}c}}x\end{{array}}"),
                format!(r"\begin{{array}}{{p{{1cm}}}}\{name} x\end{{array}}"),
                format!(r"\begin{{array}}{{c}}\multicolumn{{1}}{{c}}{{\{name}}}\end{{array}}"),
                format!("% a\n\\{name} x"),
                format!("x%\n\\{name}"),
                format!(r"\def\q{{\{name}}}\q x"),
                format!(r"\def\q#1{{\{name}#1}}\q{{x}}"),
                format!(r"\def\q#1{{#1x}}\q\{name}"),
                format!(r"\let\q\{name} \q x"),
                format!(r"\newcommand{{\q}}[1][\{name}]{{#1 x}}\q"),
                format!(r"\renewcommand{{\alpha}}{{\{name} x}}\alpha"),
            ] {
                assert!(inline(&source).is_err(), "{source}");
                assert!(display(&source).is_err(), "{source}");
                assert!(
                    serialized_for_context(MathType::DisplayMath, &source).is_err(),
                    "{source}"
                );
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
                match self.below(24) {
                    12 => {
                        let name = self.pick(UNICODE_MATH_COMMANDS);
                        formula += &format!("\\{name}{{{}}}", inner(self));
                    }
                    13 => {
                        let name = self.pick(&["bf ", "rm ", "small ", "color{red}", "kern-.5em"]);
                        formula += &format!("{{\\{name}{}}}", inner(self));
                    }
                    14 => {
                        let name = self.pick(&["over", "choose", "atop", "above1pt", "brack"]);
                        formula += &format!("{{{}\\{name} {}}}", inner(self), inner(self));
                    }
                    15 => {
                        let name = self.pick(&[
                            "textcolor{blue}",
                            "href{http://a.b/c?d=e&f#g}",
                            "ensuremath",
                            "genfrac(){0pt}{}{x}",
                            "root 3\\of",
                            "not",
                        ]);
                        formula += &format!("\\{name}{{{}}}", inner(self));
                    }
                    16 => {
                        let name = self.pick(&[
                            "raisebox{1pt}[2pt]",
                            "framebox[3em][l]",
                            "colorbox{red}",
                            "textbf",
                            "emph",
                            "hbox",
                        ]);
                        formula += &format!("\\{name}{{a \\'e {{\\bf b}} \\({}\\)}}", inner(self));
                    }
                    17 => {
                        formula += &format!(
                            "\\begin{{array}}{{@{{{}}}c|p{{2cm}}*{{2}}{{r}}}}{}&if ${}$ \\emph{{so}}&x\\\\\\cline{{1-2}}\\multicolumn{{2}}{{c}}{{{}}}\\end{{array}}",
                            inner(self),
                            inner(self),
                            inner(self),
                            inner(self)
                        );
                    }
                    18 => {
                        formula += self.pick(&[
                            "\\hspace{1em}",
                            "\\rule{1em}{2pt}",
                            "\\hskip 1em",
                            "\\mkern3mu",
                            "\\eqref{a:b}",
                            "α",
                            "≤ ",
                            "x^π",
                            "\\mathop:",
                        ]);
                    }
                    19 => formula += &format!("x % {}\n ", self.pick(SYMBOLS)),
                    20 => {
                        formula += &format!("{{\\def\\q#1{{#1\\alpha}}\\q{{{}}}}}", inner(self));
                    }
                    21 => formula += &format!("\\sideset{{_{{{}}}}}{{'}}\\sum", inner(self)),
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
            "%\n",
            "% a\n",
            "\\def\\q{",
            "\\def\\q#1{#1\\input}",
            "\\let\\q\\input ",
            "\\newcommand{\\q}{\\write}",
            "\\q",
            "\\gdef\\q{}",
            "#1}",
            "\\href{run:x}{",
            "\\href{http://a.b}{",
            "\\href{http://",
            "\\text{\\url{http://a}",
            "\\color{",
            "\\color{red}",
            "red!50}",
            "\\kern",
            "1em",
            "plus 1fill",
            "\\hskip1em",
            "\\rule{1em}{",
            "\\over",
            "\\buildrel",
            "\\root",
            "\\of",
            "\\rm",
            "\\'",
            "\\begin{array}{p{1cm}}",
            "@{",
            "*{9}{",
            "\\multicolumn{2}{c}{",
            "\\cline{1-",
            "\\intertext{",
            "\\eqno",
            "\\ref{",
            "α",
            "\u{2028}",
            "\u{200b}",
            "\u{fffe}",
        ];
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        let mut accepted = [0, 0];
        for round in 0..24_000 {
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
            (r"\def\R{\mathbb R}x\in\R % set", r"x\in\mathbb {R}"),
            (r"α\le\frac π2", r"α\le\frac {π}{2}"),
            (r"\mathrel{\mathop:}=", r"\mathrel{\mathop:}="),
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
            (r"\text{\(x\)}", r"\( in the text"),
            (r"\text{\bf a}", r"\bf in the text"),
            (r"{\rm d}x", r"\rm is not"),
            (r"a\hspace{1em}b", r"\hspace is not"),
            (r"a\sp{2}", r"\sp is not"),
            (r"\newcommand\q{x}\q", r"\newcommand is not"),
            (r"a \\ b", r"\\ outside"),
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
        for (corpus, least) in [
            (
                &include_bytes!("../../tests/compat/pdf/writer/formula-corpus.json")[..],
                150,
            ),
            (
                include_bytes!("../../tests/compat/pdf/writer/more-formulas.json"),
                70,
            ),
            (
                include_bytes!("../../tests/compat/pdf/writer/unicode-formulas.json"),
                40,
            ),
        ] {
            let corpus = crate::json::decode(corpus).unwrap();
            let mut count = 0;
            crate::writer::walk_document_inlines(&corpus, &mut |event| {
                if let crate::writer::InlineEvent::Math(kind, source) = event {
                    count += 1;
                    check_output(kind, &serialized(kind, source)?);
                }
                Ok::<(), String>(())
            })
            .unwrap();
            assert!(count >= least, "{count}");
        }
    }
}
