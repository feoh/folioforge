# Syntax-highlighting fixtures

These independently authored JSON ASTs exercise native tokenization and target rendering. `rust-numbered.json` is compared with the checksum-pinned Pandoc 3.14 output for HTML and LaTeX; the HTML and TeX reference snapshots are retained alongside it. `unknown-language.json` verifies that an unavailable syntax grammar preserves code as plain content. Tests also cover no-highlight output, built-in style selection, and LaTeX `listings` mode.

The fixtures demonstrate only the token categories and line-number behavior covered here. Folioforge uses an in-process Syntect grammar bundle and does not claim complete Pandoc/Skylighting syntax, theme, or language-alias parity.

## Program tokens

`tide-programs.json` is a document of short programs written for this repository, one code block per language. Folioforge's own lexers must give each token the class that pinned Pandoc 3.14 gives it. The lexers were written from observed output for programs like these; no syntax definition files were consulted or copied.

The case is `html-writer-highlighted-programs`; run it with `xtask compat writer html`.

`LANGUAGE-programs.json` holds snippets of one language, also written for this repository; the case is `html-writer-highlighted-LANGUAGE`. `GROUP-languages.json` holds samples of languages without a lexer of their own; those cases are known gaps.
