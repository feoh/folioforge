# Syntax-highlighting fixtures

These independently authored JSON ASTs exercise native tokenization and target rendering. `rust-numbered.json` is compared with the checksum-pinned Pandoc 3.14 output for HTML and LaTeX; the HTML and TeX reference snapshots are retained alongside it. `unknown-language.json` verifies that an unavailable syntax grammar preserves code as plain content. Tests also cover no-highlight output, built-in style selection, and LaTeX `listings` mode.

The fixtures demonstrate only the token categories and line-number behavior covered here. `docs/syntax-highlighting.md` says where the tokens of each language come from and which ones differ from Pandoc's.

## Program tokens

`tide-programs.json` is a document of short programs written for this repository, one code block per language. Folioforge's own lexers must give each token the class that pinned Pandoc 3.14 gives it. The lexers were written from observed output for programs like these, not from syntax definition files.

The case is `html-writer-highlighted-programs`; run it with `xtask compat writer html`.

`LANGUAGE-programs.json` holds snippets of one language, also written for this repository; the case is `html-writer-highlighted-LANGUAGE`. `GROUP-languages.json` holds samples of languages that a bundled syntax definition covers.

## Bundled definitions

`GROUP-definitions.json` holds snippets for the languages of the bundled definitions, one or more for each of the 126; the cases are `html-writer-highlighted-GROUP-definitions`. The snippets of the two `more-` files were written after the reader of the definitions and compared once, so they had no part in making it. `left-out-definitions.json` and `borrowed-rules-programs.json` hold samples that need a definition which is not bundled; a lexer stands for it. `borrowed-rules-in-markdown.json` and `php-pages-and-borrowed-blocks.json` hold blocks whose end Pandoc misses or that `?>` ends. All snippets were written for this repository.

`ranges-fields-and-documentation-programs.json` holds ranges and lists in braces of Bash, replacement fields in format strings of Python and documentation strings of Clojure.

`bash-loops-in-cases.json` holds a script with loops inside a `case`, subscripts and patterns after `=~`.

`bash-rare-forms.json`, `perl-here-documents-in-calls.json`, `cmake-documentation-comments.json` and `latex-listings-in-lua.json` hold rarer forms, for which Bash, Perl, CMake and LaTeX take their bundled definitions. `shells-by-their-definitions.json` and `cmake-documentation-and-latex-listings.json` hold more of them. `lua-metatables.json` holds names of Lua that start with an underscore. `lua-methods-and-calls.json` and `lua-names-and-mistakes.json` hold how the place of a name decides its color in Lua, and what Pandoc marks as a mistake; `lua-inside-latex.json` holds Lua whose open blocks hide the end mark of LaTeX. `unfinished-and-odd-code.json`, `borrowed-code-and-its-marks.json` and `lua-comments-with-odd-marks.json` hold odd code of PHP, reStructuredText, Jira, HTML and Lua.

`marks-in-comments.json` holds `noqa:`, `NOLINT`, tags of SPDX and settings for Kate in comments of several languages. `php-names-and-code-in-strings.json`, `rest-names-and-fields.json`, `parts-of-differences.json`, `jira-code-and-its-end.json` and `lua-documentation-over-lines.json` hold what decides colors in PHP, reStructuredText, Diff, Jira and Lua. `definitions-before-lexers.json` holds code whose tokens come from a bundled definition although the language has a lexer too. `c-csharp-and-r-rare-forms.json` and `c-csharp-and-r-odd-code.json` hold rare and odd code of C, C# and R, and `marks-of-groups-in-comments.json` comments of Doxygen that start in unusual ways, in the languages without a bundled definition.

`Mini-Harbour.syntax` is `mini.syntax` under a name that is not the short name of a language, and `mini.css` a style sheet for a book.
