# LaTeX reader

Folioforge's `latex` input adapter is a native, non-executing parser that aims at the observed behavior of Pandoc 3.14's LaTeX reader. It does not invoke TeX, LaTeX, Pandoc, a shell, or a network service. The pinned Pandoc 3.14 executable is used only by the external differential test runner.

## How it works

The source is lexed once into tokens that keep their exact text. Macros and conditionals are expanded when a token is read, so expansion applies everywhere, including tables, math and raw TeX. Constructs are tried in turn; a reading that fails is undone together with the metadata, labels, counters and local macros it set. Heading levels, identifiers, reference numbers and footnote texts are settled in a last pass over the document.

The code is in `crates/folio-formats/src/latex/reader/`: `tokens` and `input` (lexing and the token stream), `macros`, `parser` (shared state), `inlines`, `blocks`, `tables`, `math`, `citations`, `units` (siunitx), `names` (what commands stand for), `finish` (the last pass).

## Coverage

- Preamble metadata, `abstract`, bibliography files, `\part` to `\subparagraph`, labels and numbered references.
- `\newcommand` and its relatives, `\def` with delimited parameters, `\let`, `\DeclareMathOperator`, `\NewDocumentCommand` (`m`, `o`, `O`, `s`), `\newenvironment`, `\newif` and `\iftrue`/`\iffalse`.
- Font commands and declarations, accents, symbols, quotes, links, notes, colors, `babel`, `polyglossia`, `csquotes`, `glossaries`, `natbib`, `biblatex` and `siunitx` commands.
- Lists, quotations, `tabular`, `tabular*`, `tabularx`, `longtable`, `booktabs`, `\multicolumn`, `\multirow`, figures, subfigures, tables, theorems, proofs, `verbatim`, `fancyvrb`, `listings`, `minted` and `alltt`.
- Inline and display math, kept as TeX source with the document's macros applied.
- Unknown commands are left out and unknown environments become divisions. With `raw_tex` both are kept as raw LaTeX.

`\input`, `\include`, `\lstinputlisting` and similar commands read a file only from a granted resource root. Otherwise the file is reported as a warning and left out, as in the reference. `\includegraphics` embeds granted local files and otherwise keeps the reference.

## Known differences

- `\expandafter`, `^^` notation, `\csname` and category codes are not evaluated as TeX would; results for macro-package source code differ from the reference in places.
- With `raw_tex`, an unknown environment that contains `\verb` or a URL with `%` keeps its exact source; the reference repeats part of it. An `abstract` inside such an environment does not set metadata.
- Malformed table captions and environments that never close may be recovered differently.
- `\today` is the UTC date, or the one in `SOURCE_DATE_EPOCH`.

## Limits

Input is limited to 8 MiB, nesting to 512 levels, macro expansion to 6,000,000 tokens and 10,000 expansions without a token, included files to 100, tables to 1,000 columns and 1,000,000 cells, and the parser to a number of steps proportional to the input. Exceeding a limit is an error.

## Extensions

| Extension | Default | Behavior |
| --- | --- | --- |
| `auto_identifiers` | on | Generates heading identifiers; `gfm_auto_identifiers` and `ascii_identifiers` change their form. |
| `latex_macros` | on | Applies user macros. When off, definitions are kept as raw LaTeX. |
| `raw_tex` | off | Keeps unknown commands and environments as raw LaTeX. |
| `smart` | on | Pairs TeX quotes. Dashes and apostrophes are converted either way, as in the reference. |
| `literate_haskell` | off | Reads `code` environments and `|code|`. |
| `east_asian_line_breaks` | off | Drops line breaks between wide characters. |
| `empty_paragraphs`, `task_lists` | off | Accepted; the reference shows no effect on LaTeX input. |

## Differential fixtures

Independent source probes and Pandoc 3.14 snapshots are in `crates/folio-formats/tests/compat/latex/reader/`. Run them with:

```sh
cargo run --locked --offline -p xtask -- compat reader latex \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

Extension overrides are separate reader names in the case selector (for example `latex+raw_tex`, `latex-latex_macros`, or `latex-smart`).
