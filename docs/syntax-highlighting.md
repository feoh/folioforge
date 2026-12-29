# Syntax highlighting

Folioforge splits code into tokens itself; it does not start Pandoc or another
program. The first class of a code block or of inline code that names a known
language decides the language. Names, aliases and file extensions are those of
Pandoc 3.14. Code of an unknown language stays plain, as in Pandoc (`tsx` is
such a name).

## Languages

Of the 194 names that `pandoc --list-highlight-languages` prints, these 55 have
their own lexer in `crates/folio-formats/src/highlight/lexers`:

awk, bash, c, clojure, cmake, commonlisp, cpp, cs, css, dart, diff,
dockerfile, elixir, erlang, fsharp, go, graphql, groovy, haskell, html, ini,
isocpp, java, javascript, json, julia, kotlin, latex, lua, makefile, matlab,
monobasic, nix, objectivec, ocaml, octave, perl, php, powershell, protobuf,
python, r, ruby, rust, scala, scheme, sed, sql, swift, terraform, toml,
typescript, xml, yaml, zig.

Each of them gives its pinned everyday snippets the tokens that Pandoc 3.14
gives them (cases `html-writer-highlighted-*`). Rare constructs can still come
out differently.

The lexers were written from output that Pandoc was observed to give, not from
syntax definition files. Many of them are tables of contexts and rules that one
lexer reads (`lexers/table.rs`). Its patterns take linear time and look at most
1,024 bytes ahead. Documentation comments in the manner of Doxygen and
JSDoc have one lexer for all languages (`lexers/doxygen.rs`). The word lists in `lexers/words`, `java_classes.txt` and
`cmake_words.txt` hold candidate words that Pandoc was seen to mark.

The other names have no lexer of their own:

| What the code gets | Languages |
| --- | --- |
| Tokens of a bundled generic grammar, which often differ from Pandoc's | actionscript, ada, asciidoc, asp, bibtex, cabal, cobol, coffee, crystal, csv, d, desktop, dot, elm, email, glsl, gpr, haml, idris, javadoc, jinja, jsp, llvm, markdown, mediawiki, nasm, nginx, nim, ninja, ocamllex, ocamlyacc, odin, orgmode, pascal, purescript, qml, racket, rest, rhtml, sass, scss, sml, systemverilog, tcl, textile, typst, verilog, vhdl, vue, xslt, zsh |
| No tokens: the code stays plain, while Pandoc marks most of these | abc, abnf, agda, apache, asn1, ats, boo, changelog, coldfusion, comments, context, curry, debiancontrol, djangotemplate, dosbat, doxygen, doxygenlua, dtd, eiffel, elixireex, elixirheex, fasm, fortranfixed, fortranfree, gap, gcc, gdscript, gleam, gnuassembler, hamlet, haxe, idl, j, javascriptreact, jira, k, lex, lilypond, literatecurry, literatehaskell, logfile, m4, mandoc, mathematica, maxima, mermaid, meson, metafont, mips, modelines, modula2, modula3, mustache, noweb, objectivecpp, opencl, pike, postscript, povray, prolog, pure, purebasic, q, quarto, raku, rdoc, relaxng, relaxngcompact, rmarkdown, roff, rtf, sas, sci, sgml, sparql, spdxcomments, sqlmysql, sqlpostgresql, stan, stata, tcsh, texinfo, tlaplus, todo, xorg, xul, yacc |
| No tokens, as in Pandoc | default |

Six known-gap cases, `html-writer-highlighted-*-languages`, hold samples of
them: markup, shell, query, science, systems and hardware.

The generic grammars come from `two-face` 0.5.3 (MIT OR Apache-2.0) with
Syntect 5.3.0 (MIT).

## Writers

These writers mark the tokens: ansi, beamer, chunkedhtml, context, docx,
dzslides, epub, epub2, epub3, fodt, html, html4, html5, ipynb, latex, man, ms,
odt, opendocument, pptx, revealjs, s5, slideous, slidy and typst. These are the
writers in which Pandoc 3.14 does so. HTML line numbers follow the
`numberLines` class and the `startFrom` attribute, which may be any whole
number; another value counts as 1.

## Options

- `--syntax-highlighting=none`, or the deprecated `--no-highlight`, leaves code
  without tokens.
- `--syntax-highlighting=default` is the default.
- `--syntax-highlighting=STYLE` takes pygments, tango, espresso, zenburn, kate,
  monochrome, breezedark, haddock, or a KDE theme file. `--highlight-style` is
  the deprecated spelling.
- `--syntax-highlighting=idiomatic`, or the deprecated `--listings`, leaves the
  highlighting to the output format, such as the `listings` package of LaTeX.
- `--syntax-definition=FILE` reads a syntax definition in KDE's XML format. It
  may be given up to 16 times, and the first definition that has the language
  of the code is used, before the lexers above. A definition file may have
  1 MiB. Definitions that use rules of a built-in language are a known gap.

## Limits

A limit never makes a conversion fail. Code that reaches one is written like
code of an unknown language, with all its text, and a warning names the limit.

| Code in | Block | Line | Tokens | Work |
| --- | --- | --- | --- | --- |
| A language with its own lexer | 8 MiB | no limit | 2,000,000 | |
| A language with a generic grammar | 8 MiB | 64 KiB | 2,000,000 | |
| A language from `--syntax-definition` | 512 KiB | 64 KiB | 2,000,000 | 50,000,000 steps |

The lexers take linear time, on long lines too. In an optimized build on the
development machine, a JSON file of 1 MB on one line takes 0.1 s and 62 MB to
HTML, and 40,000 lines of Rust (1.7 MB) take 0.3 s and 145 MB. The most that
any of 11 writers took for these two was 1.4 s (ansi) and 404 MB (pptx).
