//! What `--list-highlight-languages` and `--print-highlight-style` print.

use super::css;
use super::looks::Palette;
use crate::registry::SyntaxHighlighting;

/// Short names of the languages that a class can name, as Pandoc 3.14 lists
/// them. Code in some of them gets no tokens, see `docs/syntax-highlighting.md`.
const LANGUAGES: &str = "abc abnf actionscript ada agda apache asciidoc asn1 asp ats awk bash bibtex boo c cabal \
    changelog clojure cmake cobol coffee coldfusion comments commonlisp context cpp crystal cs \
    css csv curry d dart debiancontrol default desktop diff djangotemplate dockerfile dosbat dot \
    doxygen doxygenlua dtd eiffel elixir elixireex elixirheex elm email erlang fasm fortranfixed \
    fortranfree fsharp gap gcc gdscript gleam glsl gnuassembler go gpr graphql groovy haml \
    hamlet haskell haxe html idl idris ini isocpp j java javadoc javascript javascriptreact \
    jinja jira json jsp julia k kotlin latex lex lilypond literatecurry literatehaskell llvm \
    logfile lua m4 makefile mandoc markdown mathematica matlab maxima mediawiki mermaid meson \
    metafont mips modelines modula2 modula3 monobasic mustache nasm nginx nim ninja nix noweb \
    objectivec objectivecpp ocaml ocamllex ocamlyacc octave odin opencl orgmode pascal perl php \
    pike postscript povray powershell prolog protobuf pure purebasic purescript python q qml \
    quarto r racket raku rdoc relaxng relaxngcompact rest rhtml rmarkdown roff rtf ruby rust sas \
    sass scala scheme sci scss sed sgml sml sparql spdxcomments sql sqlmysql sqlpostgresql stan \
    stata swift systemverilog tcl tcsh terraform texinfo textile tlaplus todo toml typescript \
    typst verilog vhdl vue xml xorg xslt xul yacc yaml zig zsh";

pub fn language_names() -> impl Iterator<Item = &'static str> {
    LANGUAGES.split_whitespace()
}

/// A built-in style or a theme as the JSON text that `--syntax-highlighting`
/// reads from a theme file.
pub fn style_as_theme(highlighting: &SyntaxHighlighting) -> String {
    let palette = Palette::of(highlighting);
    let color = |color: Option<&str>| {
        color.map_or_else(|| "null".to_owned(), |color| format!("\"{color}\""))
    };
    let styles = css::token_names()
        .filter_map(|token| {
            let look = palette.defined_look(token)?;
            Some(format!(
                "        \"{token}\": {{
            \"text-color\": {},
            \"background-color\": {},
            \"bold\": {},
            \"italic\": {},
            \"underline\": {}
        }}",
                color(look.color),
                color(look.background),
                look.bold,
                look.italic,
                look.underlined,
            ))
        })
        .collect::<Vec<_>>()
        .join(",\n");
    let styles = if styles.is_empty() {
        "{}".to_owned()
    } else {
        format!("{{\n{styles}\n    }}")
    };
    format!(
        "{{
    \"text-color\": {},
    \"background-color\": {},
    \"line-number-color\": {},
    \"line-number-background-color\": {},
    \"text-styles\": {styles}
}}
",
        color(palette.text),
        color(palette.background),
        color(palette.line_number),
        color(palette.line_number_background),
    )
}

#[cfg(test)]
mod tests {
    use super::language_names;
    use crate::highlight::highlighter_language;

    #[test]
    fn every_listed_language_is_known_as_a_class() {
        assert_eq!(language_names().count(), 194);
        for name in language_names().filter(|name| *name != "default") {
            assert!(highlighter_language(name).is_some(), "{name}");
        }
    }
}
