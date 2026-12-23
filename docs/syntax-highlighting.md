# Syntax highlighting

Folioforge tokenizes code blocks in-process with the pinned `two-face`/Syntect
syntax bundle. It does not launch Pandoc or an external highlighter. The first
code-block class is treated as the language, after excluding Folioforge's line
number and no-highlight flags. Unknown languages are emitted as plain code.

Bash, C, C++, CSS, Diff, Go, Haskell, HTML, Java, JavaScript, JSON, LaTeX, Lua,
Make, Perl, PHP, Python, R, Ruby, Rust, SQL, TOML, TypeScript, XML and YAML use
Folioforge's own lexers in `highlight/lexers`, which give everyday code the token
classes that Pandoc 3.14 gives it. They were written from observed output, not
from syntax definition files. Every other language uses the bundled grammars,
whose token boundaries often differ from Pandoc's.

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
- Repeated `--syntax-definition=FILE` options load local Skylighting XML
  definitions in command-line order on HTML and LaTeX routes; the first
  definition covering a code-block language is used. This subset is
  intentionally smaller than full Skylighting XML and is not equivalent to
  Syntect's Sublime YAML format. It requires the path
  `<language>/<highlighting>/<contexts>/<context>` (and optional
  `<language>/<highlighting>/<itemDatas>/<itemData>`), with a `<language>` root
  carrying `name`, space-separated `extensions`, and optional `version="1"`.
  Contexts use `lineEndContext="#stay"`; their token rules are literal
  `<StringDetect>`, `<WordDetect>`, `<DetectChar>`, `<Detect2Chars>`, or
  `<AnyChar>` patterns. `WordDetect` requires Unicode
  alphanumeric/underscore boundaries; `Detect2Chars` matches two literal
  Unicode characters and `AnyChar` maps each listed character to one token
  rule. Patterns map the
  supported attributes `Normal Text`, `Keyword`,
  `String`, `Comment`, `DecVal`, `BaseN`, `DataType`, or `Function` to Folioforge
  token classes. Context transitions may stay, switch to a named context, or
  return to `Normal` with `#pop`. Unsupported elements, attributes, regex rules,
  custom color/style fields, DTDs and custom entity references fail explicitly;
  predefined XML attribute escapes such as `&quot;` are accepted. Files are
  opened only after confirming an HTML/LaTeX writer route; reads are capped at
  256 KiB, XML nesting at 8 levels, contexts at 16, patterns at 32, each
  pattern at 32 bytes, and custom-tokenized blocks at 64 KiB. The parser
  performs no network access. Other writer routes reject the option before
  opening the file. At most 16 definition files are accepted per conversion.
  It cannot be combined with LaTeX `--listings` / `idiomatic` output, because
  that renderer bypasses syntax tokenization.

Skylighting XML supports substantially more constructs than this subset; those
constructs are rejected rather than silently ignored. Syntect's Sublime YAML
format is not treated as equivalent.

Each code block is limited to 2 MiB, each source line to 64 KiB, and the
resulting token stream to 200,000 tokens. `startFrom` must be an integer from
1 through 1,000,000. A limit or parser error fails the conversion instead of
silently truncating code. The
current syntax-scope mapping is intentionally bounded and is not a claim of
complete Pandoc/Skylighting compatibility; the pinned differential fixture
covers Rust token classes, line numbering, plain fallback, and LaTeX listings.
