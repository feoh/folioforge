# Syntax highlighting

Folioforge splits code into tokens itself; it does not start Pandoc or another
program. The first class of a code block or of inline code that names a known
language decides the language. Names, aliases and file extensions are those of
Pandoc 3.14. Code of an unknown language stays plain, as in Pandoc (`tsx` is
such a name).

## Languages

The 194 names that `pandoc --list-highlight-languages` prints get their tokens
in four ways.

### Own lexers

These 55 have their own lexer in `crates/folio-formats/src/highlight/lexers`:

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

### Bundled syntax definitions

These 126 use the definition files of KDE's KSyntaxHighlighting that Pandoc
3.14 uses itself, from `skylighting-core` 0.15.0.1:

abc, abnf, actionscript, agda, apache, asciidoc, asn1, asp, ats, bibtex, boo,
cabal, changelog, cobol, coffee, comments, context, crystal, csv, curry, d,
djangotemplate, dosbat, dot, doxygen, doxygenlua, dtd, eiffel, elixireex,
elixirheex, elm, email, fasm, fortranfixed, fortranfree, gap, gcc, gdscript,
gleam, glsl, gnuassembler, gpr, haml, hamlet, haxe, idris, j, javadoc,
javascriptreact, jinja, jsp, k, lex, lilypond, literatecurry, literatehaskell,
llvm, logfile, m4, mandoc, markdown, mathematica, maxima, mermaid, meson,
metafont, mips, modelines, modula2, modula3, mustache, nasm, nginx, nim, ninja,
noweb, objectivecpp, ocamllex, ocamlyacc, odin, orgmode, pascal, pike, povray,
prolog, pure, purebasic, purescript, q, qml, quarto, racket, raku, rdoc,
relaxng, relaxngcompact, rhtml, rmarkdown, roff, rtf, sas, sass, scss, sml,
sparql, spdxcomments, sqlmysql, sqlpostgresql, stan, stata, systemverilog, tcl,
tcsh, texinfo, textile, tlaplus, todo, typst, verilog, vhdl, vue, xorg, xslt,
xul, yacc, zsh.

The files are in `crates/folio-formats/data/syntax`, unmodified and each under
its own license; `LICENSES.md` lists them. The build packs them into one
archive in the binary, and a definition is read only when code needs it.
`highlight/definition.rs` reads them, `highlight/tokenizer.rs` applies them and
`highlight/pattern.rs` matches their regular expressions. How Pandoc treats a
rule or a pattern was found out by giving it small definitions of our own.

For each of these languages at least one snippet of ordinary code is compared
with Pandoc (cases `html-writer-highlighted-*-definitions` and
`html-writer-highlighted-*-languages`). `default` has a definition as well,
which marks nothing, as in Pandoc.

A definition can use rules of another language. Those of a language whose file
is not bundled count as absent:

| Language | Where its code stays plain | In code of |
| --- | --- | --- |
| C, C#, PHP | fenced or source blocks | markdown and orgmode |
| R | code chunks, inline code or examples | markdown, orgmode, quarto, rdoc and rmarkdown |
| Lua | embedded Lua code | context and sas |
| desktop | fenced blocks | markdown |

### Without their definition

The files of 19 languages are not bundled: two are under the GNU Free
Documentation License, one is under version 2 of the GPL only, and 16 state no
license. Seven of these languages have an own lexer (c, cs, diff, lua,
objectivec, php and r). The other 12 differ from Pandoc:

| What the code gets | Languages |
| --- | --- |
| Tokens of a generic grammar, which often differ from Pandoc's | ada, desktop, mediawiki, rest |
| No tokens: the code stays plain | coldfusion, debiancontrol, idl, jira, opencl, postscript, sci, sgml |

jira and mediawiki are left out for their license, the others because they
state none. The known-gap case `html-writer-highlighted-left-out-definitions`
holds samples of three of them and of code that needs rules of a file that is
left out.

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
  of the code is used, before the languages above. A definition file may have
  1 MiB. It can use contexts, rules and keyword lists of the other files given
  and of the bundled definitions (`##Python`); a given file hides a bundled one
  of the same name from the given files, but not from the bundled ones. Rules
  of a language that Pandoc has but that is not bundled, such as `##C`, count
  as absent, which is a known gap.

## Limits

A limit never makes a conversion fail. Code that reaches one is written like
code of an unknown language, with all its text, and a warning names the limit.

| Code in | Block | Line | Tokens | Work |
| --- | --- | --- | --- | --- |
| A language with its own lexer | 8 MiB | no limit | 2,000,000 | |
| A language with a bundled definition | 8 MiB | 64 KiB | 2,000,000 | 50,000,000 steps, or 100 for each byte if that is more |
| A language with a generic grammar | 8 MiB | 64 KiB | 2,000,000 | |
| A language from `--syntax-definition` | 512 KiB | 64 KiB | 2,000,000 | 50,000,000 steps |

A step is a rule that is tried or a step of a pattern's search, so the work
does not depend on the speed of the machine. Ordinary code takes far fewer
steps. Code that repeats a short mark thousands of times in a line can reach
the limit, because some patterns read the rest of the line at each mark.

The lexers take linear time, on long lines too. In an optimized build on the
development machine, a JSON file of 1 MB on one line takes 0.1 s and 62 MB to
HTML, and 40,000 lines of Rust (1.7 MB) take 0.3 s and 145 MB. The most that
any of 11 writers took for these two was 1.4 s (ansi) and 404 MB (pptx).

With a bundled definition, 1 MB of ordinary code in many lines took at most
0.5 s to HTML in any of the 126 languages, and 1.0 s while other work kept all
cores busy. Of 16,254 inputs of up to 200 KB that repeat one short token, the
slowest took 1.2 s, and 3.1 s under that load. The definitions add 1.0 MB
to the binary (4 percent) and no time that could be measured to a conversion
that does not use them.
