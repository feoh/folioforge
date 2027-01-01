//! Which languages go with formulas for the LaTeX engines. A definition of a
//! language in `babel` can make characters into commands and redefine
//! operators, so only languages that were compared with Pandoc are accepted.

use super::tex_math::TEXT_COMMANDS;
use crate::latex::{escape::babel_name, variables::is_loaded_on_demand};

/// Languages whose own definition in `babel` leaves formulas their meaning if
/// its shorthands are off. About 490 formulas in each looked the same as from
/// Pandoc with `pdflatex`, `xelatex` and `lualatex` of TeX Live 2023. Spanish
/// changes names of operators only, such as `lím`.
const COMPARED: &[&str] = &[
    "afrikaans",
    "albanian",
    "austrian",
    "basque",
    "brazilian",
    "breton",
    "bulgarian",
    "catalan",
    "croatian",
    "czech",
    "danish",
    "dutch",
    "esperanto",
    "estonian",
    "finnish",
    "french",
    "friulan",
    "german",
    "greek",
    "hindi",
    "icelandic",
    "interlingua",
    "irish",
    "italian",
    "latin",
    "latvian",
    "lithuanian",
    "magyar",
    "naustrian",
    "ngerman",
    "norsk",
    "nswissgerman",
    "nynorsk",
    "occitan",
    "piedmontese",
    "polish",
    "portuguese",
    "romanian",
    "romansh",
    "samin",
    "scottish",
    "serbian",
    "serbianc",
    "slovak",
    "slovene",
    "spanish",
    "swedish",
    "swissgerman",
    "turkish",
    "vietnamese",
    "welsh",
];

/// The definitions of these have no shorthands.
const ENGLISH: &[&str] = &[
    "american",
    "australian",
    "british",
    "canadian",
    "english",
    "newzealand",
];

/// Languages that the writer loads from the data files of `babel`, which leave
/// formulas alone. Loaded by name they come from older definitions, which
/// print accented letters as letters of these scripts.
const CHANGED_BY_NAME: &[&str] = &["hebrew", "thai"];

/// A language as a document or the command line names it.
pub(super) enum Language {
    /// A tag such as `de-AT`. The writer ignores one that it does not know.
    Tag(String),
    /// A name that goes to `babel` as it is.
    BabelName(String),
}

/// What decides whether the formulas of a document go with a language.
#[derive(Default)]
pub(super) struct Formulas {
    pub(super) exist: bool,
    has_backtick: bool,
    has_latin_text: bool,
    shorthands_are_off: bool,
    is_for_pdftex: bool,
}

impl Formulas {
    pub(super) fn new(engine: &str, intermediate: &[u8]) -> Self {
        Self {
            shorthands_are_off: shorthands_are_off(intermediate),
            is_for_pdftex: matches!(engine, "pdflatex" | "pdflatex-dev" | "latexmk"),
            ..Self::default()
        }
    }

    pub(super) fn add(&mut self, source: &str) {
        self.exist = true;
        self.has_backtick |= source.contains('`');
        self.has_latin_text = self.has_latin_text || has_latin_text(source);
    }

    /// Why these formulas could lose their meaning in a language.
    pub(super) fn problem_with(&self, language: &Language) -> Option<String> {
        if !self.exist {
            return None;
        }
        let (given, name) = match language {
            Language::Tag(tag) => {
                let tag = tag.replace('\\', "");
                match babel_name(&tag) {
                    Some(name) => (tag, name.to_owned()),
                    None if tag.is_empty() => (tag, String::new()),
                    None => return None,
                }
            }
            Language::BabelName(name) => (name.clone(), name.clone()),
        };
        let name = name.as_str();
        let is_by_name = matches!(language, Language::BabelName(_));
        if ENGLISH.contains(&name)
            || is_loaded_on_demand(name) && !(is_by_name && CHANGED_BY_NAME.contains(&name))
        {
            return None;
        }
        let reason = match name {
            "galician" => "whose babel definition drops the points of numbers in formulas",
            _ if !COMPARED.contains(&name) => {
                "whose babel definition could change what a formula means"
            }
            _ if !self.shorthands_are_off => {
                "unless the template loads babel with shorthands=off, because babel could take characters of a formula for commands"
            }
            "magyar" if self.has_backtick => {
                "if the text of a formula has a backtick, which babel takes for a command"
            }
            "greek" if self.is_for_pdftex && self.has_latin_text => {
                "if the text of a formula has Latin letters, because pdfTeX prints Greek ones instead; xelatex and lualatex do not"
            }
            _ => return None,
        };
        Some(format!(
            "math is unsupported with the language {given:?}, {reason}"
        ))
    }
}

/// Whether the source turns off the shorthands of `babel` wherever it loads
/// it. The text of a document has no unescaped braces there.
fn shorthands_are_off(source: &[u8]) -> bool {
    let source = String::from_utf8_lossy(source);
    let preamble = source
        .split_once("\\begin{document}")
        .map_or(&*source, |(preamble, _)| preamble);
    let mut loads = preamble
        .lines()
        .filter(|line| line.contains("{babel}"))
        .peekable();
    loads.peek().is_some()
        && loads.all(|line| {
            line.trim_start().starts_with("\\usepackage[")
                && line.contains("shorthands=off")
                && line.matches("shorthands").count() == 1
        })
}

/// Commands whose text is not looked at, and those that could hide text: with
/// them a formula counts as one that has Latin letters in its text.
const MORE_TEXT: &[&str] = &[
    "\\intertext",
    "\\raisebox",
    "\\framebox",
    "\\makebox",
    "\\colorbox",
    "\\fcolorbox",
    "\\multicolumn",
    "{array}",
    "\\def",
    "\\let",
    "\\newcommand",
    "\\renewcommand",
    "\\providecommand",
];

/// Whether the text inside a formula, not its symbols, has ASCII letters.
fn has_latin_text(formula: &str) -> bool {
    if MORE_TEXT.iter().any(|command| formula.contains(command)) {
        return true;
    }
    // Whether each open group and pair of dollar signs holds text.
    let mut open = Vec::new();
    let mut starts_text = false;
    let mut characters = formula.chars().peekable();
    while let Some(ch) = characters.next() {
        let is_text = open.last() == Some(&true);
        match ch {
            '\\' => {
                let mut name = String::new();
                while let Some(letter) = characters.next_if(char::is_ascii_alphabetic) {
                    name.push(letter);
                }
                if name.is_empty() {
                    characters.next();
                }
                starts_text = name == "tag" || TEXT_COMMANDS.contains(&name.as_str());
                continue;
            }
            '*' | ' ' if starts_text => continue,
            '{' => open.push(is_text || starts_text),
            '$' if is_text => open.push(false),
            '}' | '$' => {
                open.pop();
            }
            _ if is_text && ch.is_ascii_alphabetic() => return true,
            _ => {}
        }
        starts_text = false;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const WITHOUT_SHORTHANDS: &str =
        "\\usepackage[bidi=default,shorthands=off]{babel}\n\\begin{document}";

    fn formulas(engine: &str, preamble: &str, source: &str) -> Formulas {
        let mut formulas = Formulas::new(engine, preamble.as_bytes());
        formulas.add(source);
        formulas
    }

    fn tag(tag: &str) -> Language {
        Language::Tag(tag.into())
    }

    fn name(name: &str) -> Language {
        Language::BabelName(name.into())
    }

    #[test]
    fn compared_languages_go_with_formulas_and_others_do_not() {
        let formulas = formulas("pdflatex", WITHOUT_SHORTHANDS, "x");
        for language in [
            "en",
            "en_US",
            "ru",
            "zh-Hans",
            "zh-Hans-HK",
            "ar",
            "he",
            "th",
            "de",
            "de-AT",
            "fr",
            "es",
            "it",
            "pt",
            "pt-BR",
            "nl",
            "sv",
            "pl",
            "el",
            "cs",
            "tr",
            "hu",
            "lv",
            "de\\_CH",
            // Without a definition, nothing can change.
            "xx",
            "french",
        ] {
            assert_eq!(formulas.problem_with(&tag(language)), None, "{language}");
        }
        for language in ["gl", "gl-ES", ""] {
            assert!(
                formulas.problem_with(&tag(language)).is_some(),
                "{language}"
            );
        }
        for language in ["ngerman", "british", "russian"] {
            assert_eq!(formulas.problem_with(&name(language)), None, "{language}");
        }
        for language in ["galician", "hebrew", "thai", "de", "acadian", "xx", ""] {
            assert!(
                formulas.problem_with(&name(language)).is_some(),
                "{language}"
            );
        }
        let without = Formulas::new("pdflatex", b"");
        assert_eq!(without.problem_with(&tag("gl")), None);
    }

    #[test]
    fn languages_with_shorthands_need_them_off() {
        for (preamble, is_off) in [
            (WITHOUT_SHORTHANDS, true),
            ("\\usepackage[bidi=default]{babel}", false),
            ("\\usepackage{babel}", false),
            ("", false),
            ("\\usepackage[shorthands=off,shorthands=:!]{babel}", false),
            (
                "\\usepackage[shorthands=off]{babel}\n\\usepackage{babel}",
                false,
            ),
            (
                "\\begin{document}\n\\usepackage[shorthands=off]{babel}",
                false,
            ),
            ("\\title{[shorthands=off]\\{babel\\}}", false),
        ] {
            let formulas = formulas("xelatex", preamble, "x");
            for language in ["de", "fr", "es", "tr"] {
                assert_eq!(
                    formulas.problem_with(&tag(language)).is_none(),
                    is_off,
                    "{language}: {preamble}"
                );
            }
            assert_eq!(formulas.problem_with(&tag("en")), None);
        }
    }

    #[test]
    fn text_that_a_language_would_change_is_refused() {
        let problem = |language: &str, engine: &str, source: &str| {
            formulas(engine, WITHOUT_SHORTHANDS, source).problem_with(&tag(language))
        };
        assert!(problem("hu", "xelatex", r"\text{a `b}").is_some());
        assert_eq!(problem("de", "xelatex", r"\text{a `b}"), None);
        for (source, is_latin) in [
            (r"x + \sin y", false),
            (r"\operatorname{lcm}", false),
            (r"\text{αν } x", false),
            (r"\text{1 \% $x$ 2}", false),
            (r"\textstyle {x}", false),
            (r"\text{\{}x", false),
            (r"\text{if}", true),
            (r"\mbox{1 $x$ a}", true),
            (r"\text{1 $x_{\text{a}}$}", true),
            (r"\text{\{ a\}}", true),
            (r"x \tag*{A1}", true),
            (r"\frac{\texttt{a}}{b}", true),
            (r"\fbox{a}", true),
            (r"\raisebox{1pt}{a}", true),
            (r"\begin{array}{p{1cm}}a\end{array}", true),
            (r"\def\q{\text}\q{a}", true),
        ] {
            assert_eq!(has_latin_text(source), is_latin, "{source}");
            for engine in ["pdflatex", "pdflatex-dev", "latexmk"] {
                assert_eq!(problem("el", engine, source).is_some(), is_latin);
            }
            assert_eq!(problem("el", "xelatex", source), None);
            assert_eq!(problem("fr", "pdflatex", source), None);
        }
    }
}
