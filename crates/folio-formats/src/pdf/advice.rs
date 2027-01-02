//! What to tell a user when an engine fails or leaves something out: the error
//! without the rest of the log, and what to change in the command.

use super::{DiagnosticReader, EngineRoute, ROUTES};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Most lines of a TeX error that are shown.
const MAX_ERROR_LINES: usize = 12;
/// Most characters that a message names, and that a font is searched for.
const MAX_NAMED: usize = 10;
const MAX_SEARCHED: usize = 500;
const FONT_SEARCH_TIMEOUT: Duration = Duration::from_secs(5);

/// Fonts that are common and have many characters, the best first.
const TEXT_FONTS: &[&str] = &[
    "DejaVu Serif",
    "Noto Serif",
    "FreeSerif",
    "DejaVu Sans",
    "Noto Sans",
    "FreeSans",
];
const CODE_FONTS: &[&str] = &["DejaVu Sans Mono", "Noto Sans Mono", "FreeMono"];

/// Finds the installed fonts that have all of these characters, or only those
/// of fixed width.
type FontSearch<'a> = &'a dyn Fn(&[char], bool) -> Vec<String>;

/// The first error in the log of TeX, up to the line of the source that it
/// names, without the standing advice about the prompt of TeX.
pub(super) fn tex_error(log: &str) -> Option<String> {
    let is_start = |line: &str| {
        // The second form is that of `-file-line-error`.
        line.starts_with('!')
            || line
                .split_once("document.tex:")
                .is_some_and(|(_, rest)| rest.starts_with(|ch: char| ch.is_ascii_digit()))
    };
    let mut lines = Vec::new();
    for line in log.lines().skip_while(|line| !is_start(line)) {
        let is_source = line
            .strip_prefix("l.")
            .is_some_and(|rest| rest.starts_with(|ch: char| ch.is_ascii_digit()));
        let is_noise = line.trim_matches([' ', '.']).is_empty()
            || line.starts_with("See the LaTeX manual")
            || line.starts_with("Type ")
            || line.starts_with("For immediate help");
        if !is_noise {
            // A document must not reach the terminal with its control characters.
            lines.push(line.trim_end().replace(char::is_control, " "));
        }
        if is_source || lines.len() == MAX_ERROR_LINES {
            break;
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// What the user can do about an error of TeX, if that is known.
pub(super) fn for_tex_error(
    error: &str,
    route: EngineRoute,
    source: &[u8],
    search: FontSearch,
) -> Option<String> {
    let text = error
        .replace("(fontspec)", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if text.contains("not set up for use with LaTeX") {
        let character = text
            .split_once("(U+")
            .and_then(|(_, rest)| code_point(rest.split_once(')')?.0));
        let fonts = Fonts {
            text: true,
            code: true,
        };
        return Some(format!(
            "{} cannot print this character. XeLaTeX can, with a font that has it.\n{}",
            route.engine,
            font_options(character.as_slice(), fonts, route, source, search)
        ));
    }
    if let Some((name, _)) = text
        .split_once("The font \"")
        .and_then(|(_, rest)| rest.split_once("\" cannot be found"))
    {
        return Some(format!(
            "No installed font is called \"{name}\". This command lists the names: fc-list : family"
        ));
    }
    if let Some((name, _)) = text
        .split_once("File `")
        .and_then(|(_, rest)| rest.split_once("' not found"))
    {
        return Some(format!(
            "The TeX installation lacks {name}. Install the package that has it. Most are in texlive-latex-extra (Debian, Ubuntu) or texlive-latexextra (Arch Linux); with tlmgr, this command names the package: tlmgr search --global --file /{name}"
        ));
    }
    if route.engine.starts_with("lualatex") && text.contains("not loadable") {
        return Some(
            "LuaLaTeX cannot load fonts without luaotfload. Install it (texlive-luatex on Debian, Ubuntu and Arch Linux), or use --pdf-engine=xelatex".to_owned(),
        );
    }
    None
}

/// A warning about the characters that TeX left out because a font lacks them.
/// TeX itself only mentions them in its log and succeeds.
pub(super) fn for_missing_characters(
    log: &str,
    route: EngineRoute,
    source: &[u8],
    search: FontSearch,
) -> Option<String> {
    let mut names: Vec<String> = Vec::new();
    let mut characters = Vec::new();
    let mut fonts = Fonts::default();
    for line in log.lines() {
        let Some((name, font)) = line
            .strip_prefix("Missing character: There is no ")
            .and_then(|rest| rest.split_once(" in font "))
        else {
            continue;
        };
        let name = name.replace(char::is_control, " ");
        let character = match name.split_once("(U+") {
            Some((_, code)) => code_point(code.trim_end_matches(')')),
            None => Some(&name)
                .filter(|name| name.chars().count() == 1)
                .and_then(|name| name.chars().next()),
        };
        if !names.contains(&name) {
            names.push(name);
        }
        let font = font.to_ascii_lowercase();
        // Another font for text does not change formulas.
        if !font.contains("math") && !font.starts_with("nullfont") {
            let is_code = ["mono", "lmtt", "cmtt", "courier", "code"]
                .iter()
                .any(|part| font.contains(part));
            fonts.code |= is_code;
            fonts.text |= !is_code;
            // The same character can be missing from both fonts.
            characters.extend(
                character
                    .filter(|character| !character.is_ascii() && !characters.contains(character)),
            );
        }
    }
    if names.is_empty() {
        return None;
    }
    let more = names.len().saturating_sub(MAX_NAMED);
    names.truncate(MAX_NAMED);
    let mut message = format!(
        "Missing characters: the PDF lacks {}{}, because its fonts do not have them.",
        names.join(", "),
        if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        }
    );
    if !characters.is_empty() {
        // On standard error, later lines of a warning are indented.
        let advice = font_options(&characters, fonts, route, source, search);
        message.push_str("\n  ");
        message.push_str(&advice.replace('\n', "\n  "));
    }
    Some(message)
}

/// Which fonts of a document need another one.
#[derive(Clone, Copy, Default)]
struct Fonts {
    text: bool,
    code: bool,
}

/// The options that print these characters, with fonts that are installed.
fn font_options(
    characters: &[char],
    fonts: Fonts,
    route: EngineRoute,
    source: &[u8],
    search: FontSearch,
) -> String {
    // A font for the missing characters alone could lack others that are
    // printed now.
    let mut all = characters.to_vec();
    for character in String::from_utf8_lossy(source).chars() {
        if all.len() >= MAX_SEARCHED {
            break;
        }
        if is_printed(character) && !all.contains(&character) {
            all.push(character);
        }
    }
    let find = |fixed_width: bool, preferred: &[&str]| {
        [all.as_slice(), characters]
            .into_iter()
            .find_map(|wanted| best_font(search(wanted, fixed_width), fixed_width, preferred))
    };
    let mut options = Vec::new();
    let mut is_complete = true;
    if !matches!(
        route.engine,
        "xelatex" | "lualatex" | "lualatex-dev" | "tectonic"
    ) {
        options.push("--pdf-engine=xelatex".to_owned());
    }
    for (is_needed, name, fixed_width, preferred) in [
        (fonts.text, "mainfont", false, TEXT_FONTS),
        (fonts.code, "monofont", true, CODE_FONTS),
    ] {
        if is_needed {
            let font = find(fixed_width, preferred);
            is_complete &= font.is_some();
            options.push(format!(
                "-V {name}=\"{}\"",
                font.as_deref().unwrap_or("FONT")
            ));
        }
    }
    let mut advice = format!("Try these options: {}", options.join(" "));
    if !is_complete {
        let codes = characters
            .iter()
            .take(MAX_NAMED)
            .map(|character| format!("{:x}", u32::from(*character)))
            .collect::<Vec<_>>()
            .join(" ");
        advice.push_str(&format!(
            "\nFor FONT, no installed font was found. This command lists those that have the characters: fc-list \":charset={codes}\" family"
        ));
    }
    advice
}

fn code_point(hexadecimal: &str) -> Option<char> {
    u32::from_str_radix(hexadecimal, 16)
        .ok()
        .and_then(char::from_u32)
}

/// Whether a font needs a shape for it. Joiners, marks of direction and
/// variation selectors have none.
fn is_printed(character: char) -> bool {
    !character.is_ascii()
        && !character.is_whitespace()
        && !character.is_control()
        && !matches!(
            character,
            '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
        )
}

fn best_font(mut names: Vec<String>, fixed_width: bool, preferred: &[&str]) -> Option<String> {
    // Any other name would need more than quotation marks in some shell.
    names.retain(|name| {
        !name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || " -_.".contains(ch))
    });
    names.sort();
    names.sort_by_key(|name| {
        let rank = preferred.iter().position(|font| font == name);
        let is_patched = name.contains("Nerd Font");
        let is_mono = name.contains("Mono");
        (
            rank.unwrap_or(preferred.len()),
            is_patched,
            is_mono != fixed_width,
        )
    });
    names.into_iter().next()
}

/// Ask fontconfig, which XeTeX uses too. Its arguments hold only numbers. If
/// it is missing or slow, no font is known.
pub(super) fn installed_fonts(characters: &[char], fixed_width: bool) -> Vec<String> {
    // With the letters, a font of symbols alone does not count.
    let mut pattern = ":scalable=true:slant=0:weight=80".to_owned();
    if fixed_width {
        pattern.push_str(":spacing=100");
    }
    pattern.push_str(":charset=41 61");
    for character in characters {
        pattern.push_str(&format!(" {:x}", u32::from(*character)));
    }
    let Ok(mut child) = Command::new("fc-list")
        .args(["--format", "%{family[0]}\\n", &pattern])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return Vec::new();
    };
    let Some(reader) = child.stdout.take().map(DiagnosticReader::start) else {
        return Vec::new();
    };
    let is_finished = reader.wait(FONT_SEARCH_TIMEOUT);
    if !is_finished {
        let _ = child.kill();
    }
    let _ = child.wait();
    let output = reader.text();
    let output = String::from_utf8_lossy(&output);
    // What follows the last line end may be a part of a name.
    let complete = output.rsplit_once('\n').map_or("", |(lines, _)| lines);
    complete.lines().map(str::to_owned).collect()
}

/// What to use in place of an engine that is not installed.
pub(super) fn for_missing_engine(route: EngineRoute) -> String {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let directories = std::env::split_paths(&path).collect::<Vec<_>>();
    let is_installed = |engine: &str| {
        let file = format!("{engine}{}", std::env::consts::EXE_SUFFIX);
        directories
            .iter()
            .any(|directory| is_program(&directory.join(&file)))
    };
    let installed = ROUTES
        .iter()
        .filter(|other| other.engine != route.engine && !other.engine.ends_with("-dev"))
        .filter(|other| is_installed(other.engine))
        .map(|other| other.engine)
        .collect::<Vec<_>>();
    if installed.is_empty() {
        "Install a PDF engine, such as TeX Live, Typst or WeasyPrint, and select it with --pdf-engine=NAME".to_owned()
    } else {
        format!(
            "Install it, or select one of the engines that are installed with --pdf-engine=NAME: {}",
            installed.join(", ")
        )
    }
}

fn is_program(path: &Path) -> bool {
    path.metadata().is_ok_and(|metadata| {
        #[cfg(unix)]
        let is_executable =
            std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o111 != 0;
        #[cfg(not(unix))]
        let is_executable = true;
        metadata.is_file() && is_executable
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::resolve_route;

    fn route(engine: &str) -> EngineRoute {
        resolve_route(Some(engine), None).unwrap()
    }

    /// Only these two fonts are installed, and only they have `⠵`.
    fn search(characters: &[char], fixed_width: bool) -> Vec<String> {
        let names: &[&str] = match (characters.contains(&'漢'), fixed_width) {
            (true, _) => &[],
            (false, true) => &["Some Nerd Font Mono", "Adwaita Mono", "$(touch x)"],
            (false, false) => &["Adwaita Mono", "DejaVu Sans"],
        };
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    const UNICODE_LOG: &str = "This is pdfTeX\n(/usr/share/article.cls)\n\n! LaTeX Error: Unicode character ⠠ (U+2820)\n               not set up for use with LaTeX.\n\nSee the LaTeX manual or LaTeX Companion for explanation.\nType  H <return>  for immediate help.\n ...                                              \n                                                  \nl.432   Prints \\texttt{⠠⠵}\n                               inside\n!  ==> Fatal error occurred\n";

    #[test]
    fn only_the_error_is_taken_from_a_log() {
        assert_eq!(
            tex_error(UNICODE_LOG).unwrap(),
            "! LaTeX Error: Unicode character ⠠ (U+2820)\n               not set up for use with LaTeX.\nl.432   Prints \\texttt{⠠⠵}"
        );
        assert_eq!(
            tex_error("(./document.tex\n./document.tex:58: Undefined control sequence.\nl.58 \\a\u{1b}[2J\nrest").unwrap(),
            "./document.tex:58: Undefined control sequence.\nl.58 \\a [2J"
        );
        assert_eq!(tex_error("(./document.tex)\nno error"), None);
        let endless = format!("! Error\n{}", "more\n".repeat(1000));
        assert_eq!(
            tex_error(&endless).unwrap().lines().count(),
            MAX_ERROR_LINES
        );
    }

    #[test]
    fn a_character_that_pdftex_lacks_leads_to_an_engine_and_fonts() {
        let error = tex_error(UNICODE_LOG).unwrap();
        let advice = |source: &str| {
            for_tex_error(&error, route("pdflatex"), source.as_bytes(), &search).unwrap()
        };
        let options =
            "--pdf-engine=xelatex -V mainfont=\"DejaVu Sans\" -V monofont=\"Adwaita Mono\"";
        assert!(advice("⠠⠵").ends_with(options), "{}", advice("⠠⠵"));
        // No font has all characters, so one that has the named one must do.
        assert!(advice("⠠⠵漢").ends_with(options));
    }

    #[test]
    fn known_errors_have_advice_and_others_none() {
        for (engine, error, expected) in [
            (
                "pdflatex",
                "! LaTeX Error: File `nosuch.sty' not found.",
                "--file /nosuch.sty",
            ),
            (
                "xelatex",
                "! Package fontspec Error:\n(fontspec)      The font \"No Such\n(fontspec)      Font\" cannot be found; this may",
                "called \"No Such Font\"",
            ),
            (
                "lualatex",
                "! Font \\TU/lmr/m/n/10=[lmroman10-regular]:+tlig; at 10pt not loadable: metric d\nata not found",
                "luaotfload",
            ),
        ] {
            let advice = for_tex_error(error, route(engine), b"", &search).unwrap();
            assert!(advice.contains(expected), "{advice}");
        }
        let error = "! Undefined control sequence.\nl.58 \\undefinedthing";
        assert_eq!(for_tex_error(error, route("pdflatex"), b"", &search), None);
    }

    #[test]
    fn missing_characters_are_named_once_with_the_fonts_to_change() {
        let code = "Missing character: There is no ⠵ (U+2835) in font [lmmono10-regular]:!\n";
        let text = "Missing character: There is no ○ (U+25CB) in font [lmroman10-regular]:mapping=t\nex-text;!\n";
        let warning =
            |log: &str| for_missing_characters(log, route("xelatex"), "⠵○".as_bytes(), &search);
        assert_eq!(
            warning(&code.repeat(3)).unwrap(),
            "Missing characters: the PDF lacks ⠵ (U+2835), because its fonts do not have them.\n  Try these options: -V monofont=\"Adwaita Mono\""
        );
        let both = warning(&format!("{code}{text}")).unwrap();
        assert!(both.contains("⠵ (U+2835), ○ (U+25CB)"), "{both}");
        assert!(
            both.ends_with("-V mainfont=\"DejaVu Sans\" -V monofont=\"Adwaita Mono\""),
            "{both}"
        );
        let same = warning(&format!("{code}{}", code.replace("lmmono", "lmroman"))).unwrap();
        assert!(
            same.ends_with("-V mainfont=\"DejaVu Sans\" -V monofont=\"Adwaita Mono\""),
            "{same}"
        );
        let formula = "Missing character: There is no ○ (U+25CB) in font latinmodern-math.otf!\n";
        assert!(!warning(formula).unwrap().contains("options"));
        let unknown = warning(&code.replace("⠵ (U+2835)", "漢 (U+6F22)")).unwrap();
        assert!(unknown.contains("monofont=\"FONT\""), "{unknown}");
        assert!(
            unknown.contains("fc-list \":charset=6f22\" family"),
            "{unknown}"
        );
        assert_eq!(warning("LaTeX Warning: something else"), None);
    }
}
