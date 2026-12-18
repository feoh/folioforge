# Syntax highlighting

Folioforge tokenizes code blocks in-process with the pinned `two-face`/Syntect
syntax bundle. It does not launch Pandoc or an external highlighter. The first
code-block class is treated as the language, after excluding Folioforge's line
number and no-highlight flags. Unknown languages are emitted as plain code.

The pinned grammar provider is `two-face` 0.5.3 (MIT OR Apache-2.0), with
Syntect 5.3.0 (MIT); `two-face` ships generated grammar acknowledgements.
Their unpacked Cargo registry source directories are approximately 4.1 MiB
and 1.5 MiB respectively (5.6 MiB combined; source footprint, not measured
binary growth).
The native HTML (`html`, `html4`, `html5`) and LaTeX writers render highlighted
blocks using target-specific classes/macros. HTML line-number blocks honor the
`numberLines` class and `startFrom` attribute. LaTeX also supports Pandoc-style
`Shaded`/`Highlighting` output and an `idiomatic`/`--listings` mode for a
bounded set of languages; unknown listings languages fall back to plain code.
Standalone output supplies the required local styles/macros. Terminal/plain output
and slide-specific writers do not currently implement syntax highlighting; the
CLI rejects explicit highlighting switches for those targets rather than
silently accepting an option it cannot honor. Their existing code rendering is
left unchanged.

CLI controls:

- `--no-highlight` or `--syntax-highlighting=none` preserves code without token
  spans/macros.
- `--syntax-highlighting=default` enables native highlighting (the default).
- `--syntax-highlighting=pygments|tango|espresso|zenburn|kate|monochrome|breezedark|haddock`
  selects one of the bundled styles. The deprecated `--highlight-style=STYLE`
  alias accepts `default`, `none`, or these built-in styles and emits Pandoc's
  deprecation warning.
- `--listings` or `--syntax-highlighting=idiomatic` selects LaTeX's
  `listings` renderer for recognized languages.
- `--syntax-definition=FILE` is parsed, but local Skylighting XML definitions
  are not loaded yet. On HTML and LaTeX it fails explicitly instead of being
  ignored; on other writer routes it reports that those writers do not support
  the option. No file is opened and no network access is performed.

The accepted Pandoc definition format is Skylighting XML (the root element is
`language`); Syntect's Sublime YAML format is not a compatible substitute. A
bounded XML-to-Syntect loader is a remaining gap, so custom local definitions
are not yet applied to output.

Each code block is limited to 2 MiB, each source line to 64 KiB, and the
resulting token stream to 200,000 tokens. `startFrom` must be an integer from
1 through 1,000,000. A limit or parser error fails the conversion instead of
silently truncating code. The
current syntax-scope mapping is intentionally bounded and is not a claim of
complete Pandoc/Skylighting compatibility; the pinned differential fixture
covers Rust token classes, line numbering, plain fallback, and LaTeX listings.
