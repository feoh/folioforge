//! What control words and environments stand for, recorded from observed
//! behavior of pinned Pandoc 3.14 on a large list of candidate names.

/// Control words that stand for text, sorted for binary search.
const SYMBOLS: &[(&str, &str)] = &[
    ("AA", "Å"),
    ("AE", "Æ"),
    ("L", "Ł"),
    ("LaTeX", "LaTeX"),
    ("NoValue", "-NoValue-"),
    ("O", "Ø"),
    ("OE", "Œ"),
    ("P", "¶"),
    ("S", "§"),
    ("TeX", "TeX"),
    ("aa", "å"),
    ("abstractname", "Abstract"),
    ("ae", "æ"),
    ("backslash", "\\"),
    ("bar", "|"),
    ("bibname", "Bibliography"),
    ("ccname", "cc"),
    ("chaptername", "Chapter"),
    ("colonhyp", ":\u{ad}"),
    ("contentsname", "Contents"),
    ("copyright", "©"),
    ("dothyp", ".\u{ad}"),
    ("dots", "…"),
    ("dq", "\""),
    ("enclname", "encl"),
    ("euro", "€"),
    ("faCheck", "✓"),
    ("faClose", "✗"),
    ("figurename", "Figure"),
    ("flq", "‹"),
    ("flqq", "«"),
    ("frq", "›"),
    ("frqq", "»"),
    ("fshyp", "/\u{ad}"),
    ("glossaryname", "Glossary"),
    ("glq", "‚"),
    ("glqq", "„"),
    ("grq", "‘"),
    ("grqq", "“"),
    ("guillemetleft", "«"),
    ("guillemetright", "»"),
    ("guillemotleft", "«"),
    ("guillemotright", "»"),
    ("guilsinglleft", "‹"),
    ("guilsinglright", "›"),
    ("headtoname", "To"),
    ("hyp", "-"),
    ("hyphen", "-"),
    ("i", "ı"),
    ("indexname", "Index"),
    ("j", "ȷ"),
    ("l", "ł"),
    ("ldots", "…"),
    ("listfigurename", "List of Figures"),
    ("listtablename", "List of Tables"),
    ("lq", "‘"),
    ("lstlistingname", "Listing"),
    ("mdots", "…"),
    ("o", "ø"),
    ("oe", "œ"),
    ("pagename", "page"),
    ("partname", "Part"),
    ("pounds", "£"),
    ("prefacename", "Preface"),
    ("proofname", "Proof"),
    ("qed", "\u{a0}◻"),
    ("quotedblbase", "„"),
    ("quotesinglbase", ","),
    ("refname", "References"),
    ("rq", "’"),
    ("seealsoname", "see also"),
    ("seename", "see"),
    ("sep", ","),
    ("sim", "~"),
    ("slash", "/"),
    ("ss", "ß"),
    ("tablename", "Table"),
    ("textasciicircum", "^"),
    ("textasciitilde", "~"),
    ("textbackslash", "\\"),
    ("textbaht", "฿"),
    ("textbigcircle", "○"),
    ("textblank", "␢"),
    ("textbrokenbar", "¦"),
    ("textbullet", "•"),
    ("textcentoldstyle", "¢"),
    ("textcopyright", "©"),
    ("textdagger", "†"),
    ("textdegree", "°"),
    ("textdollar", "$"),
    ("textdong", "₫"),
    ("textgreater", ">"),
    ("textless", "<"),
    ("textlira", "₤"),
    ("textmu", "μ"),
    ("textmusicalnote", "♪"),
    ("textonehalf", "½"),
    ("textonequarter", "¼"),
    ("textparagraph", "¶"),
    ("textpertenthousand", "‱"),
    ("textpeso", "₱"),
    ("textquotedbl", "\""),
    ("textquotedblleft", "“"),
    ("textquotedblright", "”"),
    ("textquoteleft", "‘"),
    ("textquoteright", "’"),
    ("textquotesingle", "'"),
    ("textregistered", "®"),
    ("textsection", "§"),
    ("textsterling", "£"),
    ("textthreequarters", "¾"),
    ("textthreesuperior", "³"),
    ("texttwosuperior", "²"),
    ("textyen", "¥"),
    ("vdots", "⋮"),
];

pub(super) fn symbol(name: &str) -> Option<&'static str> {
    SYMBOLS
        .binary_search_by(|(known, _)| (*known).cmp(name))
        .ok()
        .map(|index| SYMBOLS[index].1)
}

/// The combining mark an accent command puts on the next letter.
pub(super) fn accent(name: &str) -> Option<char> {
    Some(match name {
        "`" => '\u{300}',
        "'" => '\u{301}',
        "^" => '\u{302}',
        "~" => '\u{303}',
        "=" => '\u{304}',
        "u" => '\u{306}',
        "." => '\u{307}',
        "\"" => '\u{308}',
        "h" => '\u{309}',
        "r" => '\u{30a}',
        "H" => '\u{30b}',
        "v" => '\u{30c}',
        "U" => '\u{30e}',
        "G" => '\u{30f}',
        "f" | "newtie" => '\u{311}',
        "d" => '\u{323}',
        "c" => '\u{327}',
        "k" | "textogonekcentered" => '\u{328}',
        "b" => '\u{331}',
        "t" => '\u{361}',
        "textcircled" => '\u{20dd}',
        _ => return None,
    })
}

/// Control words that end a paragraph wherever they appear.
pub(super) fn is_block(name: &str) -> bool {
    matches!(
        name,
        "ExplSyntaxOff"
            | "ExplSyntaxOn"
            | "ProcessKeyOptions"
            | "addbibresource"
            | "address"
            | "author"
            | "bibliography"
            | "blockcquote"
            | "blockquote"
            | "caption"
            | "centerline"
            | "chapter"
            | "closing"
            | "date"
            | "dedication"
            | "documentclass"
            | "endinput"
            | "epigraph"
            | "extratitle"
            | "fancybreak"
            | "foreignblockquote"
            | "framesubtitle"
            | "frametitle"
            | "frontispiece"
            | "hrule"
            | "hyphenblockquote"
            | "inputminted"
            | "item"
            | "lowertitleback"
            | "lstinputlisting"
            | "minisec"
            | "newtheorem"
            | "opening"
            | "par"
            | "paragraph"
            | "parbox"
            | "part"
            | "pfbreak"
            | "plainbreak"
            | "publishers"
            | "raggedright"
            | "rule"
            | "section"
            | "setdefaultlanguage"
            | "setmainlanguage"
            | "signature"
            | "strut"
            | "subject"
            | "subparagraph"
            | "subsection"
            | "subsubsection"
            | "subtitle"
            | "theoremstyle"
            | "title"
            | "titlehead"
            | "uppertitleback"
    ) || is_raw_block(name)
}

/// Control words without a meaning in the document model that nevertheless
/// end a paragraph; with `raw_tex` they are kept as raw blocks.
pub(super) fn is_raw_block(name: &str) -> bool {
    matches!(
        name,
        "addcontentsline"
            | "addtocontents"
            | "addtocounter"
            | "bibliographystyle"
            | "hyperdef"
            | "ignore"
            | "include"
            | "listoffigures"
            | "listoftables"
            | "makeglossary"
            | "makeindex"
            | "maketitle"
            | "markboth"
            | "markleft"
            | "markright"
            | "pdfannot"
            | "pdfstringdef"
            | "special"
            | "subfile"
            | "usepackage"
            | "write"
    )
}

/// Raw commands that form a block at the start of a paragraph even when text
/// follows them.
pub(super) fn is_leading_raw_block(name: &str) -> bool {
    matches!(
        name,
        "clearpage" | "hspace" | "input" | "newpage" | "pagebreak" | "vspace"
    )
}

/// Raw commands that stay inline even when they are a whole paragraph.
pub(super) fn is_raw_inline(name: &str) -> bool {
    matches!(
        name,
        "Cref"
            | "autoref"
            | "cref"
            | "eqref"
            | "hbox"
            | "index"
            | "label"
            | "mbox"
            | "noindent"
            | "ref"
            | "vbox"
            | "vref"
    )
}

/// Size and fill switches, which leave a following group alone.
pub(super) fn is_switch(name: &str) -> bool {
    matches!(
        name,
        "Huge"
            | "LARGE"
            | "Large"
            | "footnotesize"
            | "hfil"
            | "hfill"
            | "hfilneg"
            | "huge"
            | "large"
            | "normalsize"
            | "scriptsize"
            | "small"
            | "tiny"
            | "vfil"
            | "vfill"
            | "vfilneg"
    )
}

/// The form attribute and suffix of `glossaries` and `acronym` commands.
pub(super) fn acronym(name: &str) -> Option<&'static str> {
    Some(match name {
        "Ac" | "Gls" | "ac" | "gls" => "singular+short",
        "Acp" | "Glspl" | "acp" | "glspl" => "plural+short",
        "Acf" | "Acrfull" | "acf" | "acrfull" => "singular+full",
        "Acfp" | "acfp" => "plural+full",
        "Acs" | "Acrshort" | "acs" | "acrshort" => "singular+abbrv",
        "Acsp" | "acsp" => "plural+abbrv",
        "Acl" | "Acrlong" | "GLSdesc" | "Glsdesc" | "acl" | "acrlong" | "glsdesc" => {
            "singular+long"
        }
        "Aclp" | "GLSdescplural" | "Glsdescplural" | "aclp" | "glsdescplural" => "plural+long",
        _ => return None,
    })
}

/// The BCP 47 tag of a `babel` language name.
pub(super) fn babel_language(name: &str) -> Option<&'static str> {
    Some(match name {
        "american" => "en-US",
        "australian" => "en-AU",
        "austrian" => "de-AT-1901",
        "british" => "en-GB",
        "canadian" => "en-CA",
        "german" => "de-DE-1901",
        "naustrian" => "de-AT",
        "newzealand" => "en-NZ",
        "ngerman" => "de-DE",
        "nswissgerman" => "de-CH",
        "slovene" => "sl",
        "polutonikogreek" => "el-polyton",
        "swissgerman" => "de-CH-1901",
        _ => return language(name),
    })
}

/// The BCP 47 tag of a `polyglossia` language name with its options.
pub(super) fn polyglossia_language(
    name: &str,
    options: &[(String, String)],
) -> Option<&'static str> {
    let options: Vec<(&str, &str)> = options
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let known = options
        .iter()
        .find(|(key, _)| matches!(*key, "variant" | "locale"))
        .map_or("", |(_, value)| value);
    Some(match (name, known) {
        ("german", _) => match options.as_slice() {
            [("variant", "austrian"), ("spelling", "old")] => "de-AT-1901",
            [("variant", "austrian")] => "de-AT",
            [("variant", "swiss"), ("spelling", "old")] => "de-CH-1901",
            [("variant", "swiss")] => "de-CH",
            [("spelling", "old")] => "de-DE-1901",
            _ => "de",
        },
        ("english", "american") => "en-US",
        ("english", "australian") => "en-AU",
        ("english", "british") => "en-GB",
        ("english", "canadian") => "en-CA",
        ("english", "newzealand") => "en-NZ",
        ("greek", "ancient") => "grc",
        ("greek", "poly") => "el-polyton",
        ("latin", "classic") => "la-x-classic",
        ("arabic", "algeria") => "ar-DZ",
        ("arabic", "libya") => "ar-LY",
        ("arabic", "mashriq") => "ar-SY",
        ("arabic", "mauritania") => "ar-MR",
        ("arabic", "morocco") => "ar-MA",
        ("arabic", "tunisia") => "ar-TN",
        _ => return language(name),
    })
}

fn language(name: &str) -> Option<&'static str> {
    Some(match name {
        "afrikaans" => "af",
        "albanian" => "sq",
        "amharic" => "am",
        "arabic" => "ar",
        "armenian" => "hy",
        "asturian" => "ast",
        "basque" => "eu",
        "bengali" => "bn",
        "breton" => "br",
        "bulgarian" => "bg",
        "catalan" => "ca",
        "coptic" => "cop",
        "croatian" => "hr",
        "czech" => "cs",
        "danish" => "da",
        "divehi" => "dv",
        "dutch" => "nl",
        "english" => "en",
        "esperanto" => "eo",
        "estonian" => "et",
        "farsi" => "fa",
        "finnish" => "fi",
        "french" => "fr",
        "friulan" => "fur",
        "galician" => "gl",
        "greek" => "el",
        "gujarati" => "gu",
        "hebrew" => "he",
        "hindi" => "hi",
        "icelandic" => "is",
        "indonesian" => "id",
        "interlingua" => "ia",
        "irish" => "ga",
        "italian" => "it",
        "japanese" => "ja",
        "kannada" => "kn",
        "khmer" => "km",
        "korean" => "ko",
        "kurmanji" => "kmr",
        "lao" => "lo",
        "latin" => "la",
        "latvian" => "lv",
        "lithuanian" => "lt",
        "lowersorbian" | "lsorbian" => "dsb",
        "magyar" => "hu",
        "malayalam" => "ml",
        "marathi" => "mr",
        "mongolian" => "mn",
        "nko" => "nqo",
        "norsk" => "no",
        "nynorsk" => "nn",
        "occitan" => "oc",
        "oriya" => "or",
        "piedmontese" => "pms",
        "polish" => "pl",
        "portuguese" => "pt",
        "punjabi" => "pa",
        "romanian" => "ro",
        "romansh" => "rm",
        "russian" => "ru",
        "samin" => "se",
        "sanskrit" => "sa",
        "scottish" => "gd",
        "serbian" => "sr",
        "serbianc" => "sr-Cyrl",
        "slovak" => "sk",
        "slovenian" => "sl",
        "spanish" => "es",
        "swedish" => "sv",
        "syriac" => "syr",
        "tamil" => "ta",
        "telugu" => "te",
        "thai" => "th",
        "tibetan" => "bo",
        "turkish" => "tr",
        "turkmen" => "tk",
        "ukrainian" => "uk",
        "uppersorbian" | "usorbian" => "hsb",
        "urdu" => "ur",
        "vietnamese" => "vi",
        "welsh" => "cy",
        _ => return None,
    })
}

/// The class of a `listings` language.
pub(super) fn listings_class(language: &str) -> String {
    match language {
        "Assembler" => "gnuassembler",
        "Basic" => "purebasic",
        "C" => "objectivec",
        "Caml" => "ocaml",
        "Lisp" => "commonlisp",
        "make" => "makefile",
        "Modula-2" => "modula2",
        "Oberon-2" => "oberon2",
        "PL/I" => "pli",
        "TeX" => "latex",
        "ABAP" | "ACM" | "ACSL" | "Ada" | "Algol" | "Ant" | "Awk" | "C++" | "CIL" | "Clean"
        | "Cobol" | "Comal80" | "Delphi" | "Eiffel" | "Elan" | "Euphoria" | "Fortran" | "GAP"
        | "GCL" | "Gnuplot" | "Go" | "HTML" | "Haskell" | "IDL" | "JVMIS" | "Java" | "LLVM"
        | "Lingo" | "Logo" | "Lua" | "ML" | "Mathematica" | "Matlab" | "Mercury" | "MetaPost"
        | "Miranda" | "Mizar" | "MuPAD" | "NASTRAN" | "OCL" | "Octave" | "Oz" | "PHP" | "POV"
        | "Pascal" | "Perl" | "PostScript" | "Prolog" | "Promela" | "Python" | "R" | "RSL"
        | "Reduce" | "Rexx" | "Ruby" | "S" | "SAS" | "SHELXL" | "SPARQL" | "SQL" | "Scala"
        | "Scilab" | "Simula" | "Swift" | "VBScript" | "VHDL" | "VRML" | "Verilog" | "XML"
        | "XSLT" => return language.to_ascii_lowercase(),
        _ => language,
    }
    .to_owned()
}
