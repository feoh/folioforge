# Syntax highlighting

Folioforge splits code into tokens itself; it does not start Pandoc or another
program. The first class of a code block or of inline code that names a known
language decides the language. Names, aliases and file extensions are those of
Pandoc 3.14. Code of an unknown language stays plain, as in Pandoc (`tsx` is
such a name).

## Languages

The 194 names that `pandoc --list-highlight-languages` prints get their tokens
in two ways.

### Own lexers

These 67 have their own lexer in `crates/folio-formats/src/highlight/lexers`:

ada, awk, bash, c, clojure, cmake, coldfusion, commonlisp, cpp, cs, css, dart,
debiancontrol, desktop, diff, dockerfile, elixir, erlang, fsharp, go, graphql,
groovy, haskell, html, idl, ini, isocpp, java, javascript, jira, json, julia,
kotlin, latex, lua, makefile, matlab, mediawiki, monobasic, nix, objectivec,
ocaml, octave, opencl, perl, php, postscript, powershell, protobuf, python, r,
rest, ruby, rust, scala, scheme, sci, sed, sgml, sql, swift, terraform, toml,
typescript, xml, yaml, zig.

Each of them gives its pinned everyday snippets the tokens that Pandoc 3.14
gives them (cases `html-writer-highlighted-*`). Rare constructs can still come
out differently.

For 48 of them the bundled definition, which Pandoc uses too, gives the tokens. Their
lexers take over only for code that reaches a limit of the definition, such as a line of
more than 64 KiB. The other 19 are those whose definition is not bundled (see below).

The lexers were written from output that Pandoc was observed to give, not from
syntax definition files. Many of them are tables of contexts and rules that one
lexer reads (`lexers/table.rs`). Its patterns take linear time and look at most
1,024 bytes ahead. Documentation comments in the manner of Doxygen
take the bundled definition, and a lexer that all languages share
(`lexers/doxygen.rs`) where they reach a limit of it. Words such as
`TODO`, tags of SPDX, marks of regions and settings for the editor Kate stand
out in the comments of every language. The word lists in `lexers/words`, `java_classes.txt` and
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

A definition can use rules of another language. If the file of that language is
not bundled, its own lexer takes the text that no other rule matches, such as
the R code of R Markdown and of R manual pages, C and PHP in Markdown and Org,
and Lua in ConTeXt. The rules of the outer definition count between its tokens.
Strings, comments and conditions of the inner language keep those rules out, as
in Pandoc.

The end `?>` of PHP leaves such a block, and some marks of the inner language, such
as a number in PHP or a reference in reStructuredText, make Pandoc forget how the
block began and so miss its end. Folioforge does the same.

Code between marks `{code}` of Jira ends where the rules of its language let the mark
count, so a mark in a string or a comment does not end it.

Patterns match as in Pandoc, with one exception that no bundled definition needs: for a
group that repeats as rarely as possible right inside another repeat, such as
`(?:(?:a)+?)+`, Pandoc's engine drops some of the ways to match and so can find a shorter
text or none.

### Definitions that are not bundled

The files of 19 languages are not bundled: two are under the GNU Free
Documentation License (jira and mediawiki), one is under version 2 of the GPL
only (r), and 16 state no license. Each of these languages has an own lexer:
ada, c, coldfusion, cs, debiancontrol, desktop, diff, idl, jira, lua, mediawiki,
objectivec, opencl, php, postscript, r, rest, sci and sgml. What Pandoc calls
`idl` is the interface language of CORBA, not the Interactive Data Language, and
a block `{code}` of Jira without the name of a language counts as Java.

A custom definition can move into a context of these languages by name, as in
`context="Commentar 1##C"`. Which names Pandoc has, and what it does there, was found by
moving to them with definitions of our own. `highlight/left_out.rs` lists those that
Folioforge knows: the first context of each but Debian Control and scilab, whose names were
not found, the PHP code `phpsource`, and comments and strings that only an end mark, a line
end and simple escapes make up. All other moves by
name count as absent, and the text stays in the context that it is in. Pandoc has more such
contexts, for instance the formats in a string of C, directives or the suffix of a number.
They stay out for two reasons. Each is a part of the rules of its language, so its tokens
say little about what comes after it, and a full copy would need the definition. And the
names can only be guessed, so Folioforge cannot tell a context that it does not know from
one that Pandoc lacks too. Pandoc leaves code plain with a warning in the second case;
Folioforge gives no warning in either.

A custom definition that includes the rules of such a context, as in
`<IncludeRules context="Commentar 1##C"/>`, gets just those rules if the context is a comment,
a string or a plain line of that list. With the first context or one that is not known, the
lexer of the whole language stands for them.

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
  of the same name from the given files, but not from the bundled ones. The
  own lexer of a language stands for its rules if Pandoc has the language but
  its definition is not bundled (`##C`), and for a move to its first context,
  with or without its name (`##C`, `Normal##C`). A move by name into a comment
  or a plain string of such a language works too (see below).

## Limits

A limit never makes a conversion fail. Code that reaches one is written like
code of an unknown language, with all its text, and a warning names the limit.
The warning is missing for code inside a block `{code}` of Jira that reaches a
limit of its own language.
Code in a language that has a bundled definition and a lexer keeps colors when it
reaches a limit of the definition, but those of the lexer, and draws no warning. For
these 48 the definition may take 200,000 steps, or 100 for each byte if that is more.

| Code in | Block | Line | Tokens | Work |
| --- | --- | --- | --- | --- |
| A language with its own lexer | 8 MiB | no limit | 2,000,000 | |
| A language with only a bundled definition | 8 MiB | 64 KiB | 2,000,000 | 50,000,000 steps, or 100 for each byte if that is more |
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
