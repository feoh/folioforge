# Syntax-highlighting fixtures

These independently authored JSON ASTs exercise native tokenization and target rendering. `rust-numbered.json` is compared with the checksum-pinned Pandoc 3.14 output for HTML and LaTeX; the HTML and TeX reference snapshots are retained alongside it. `unknown-language.json` verifies that an unavailable syntax grammar preserves code as plain content. Tests also cover no-highlight output, built-in style selection, and LaTeX `listings` mode.

The fixtures demonstrate only the token categories and line-number behavior covered here. Folioforge uses an in-process Syntect grammar bundle and does not claim complete Pandoc/Skylighting syntax, theme, or language-alias parity.
