# LaTeX reader

Folioforge's `latex` input adapter is a bounded, native, non-evaluating parser for a documented LaTeX subset. It does not invoke TeX, LaTeX, Pandoc, a shell, or a network service. The pinned Pandoc 3.14 executable is used only by the external differential test runner.

## Supported subset

- UTF-8 source up to 8 MiB, with CRLF/CR normalized and tabs expanded to four spaces.
- `\\title`, `\\author`, and `\\date` metadata plus `\\maketitle`.
- Sectioning commands `\\chapter`, `\\section`, `\\subsection`, `\\subsubsection`, and `\\paragraph`, with generated identifiers.
- Paragraphs, nested `quote`/`quotation`, `itemize` and `enumerate` environments.
- `tabular` and `table`/`table*` with a caption, simple `&` cells, and `\\` row separators.
- `align`, `equation`, and `gather` display math; `$...$`/`\\(...\\)` inline math and `$$...$$`/`\\[...\\]` display math; `\\\\` hard line breaks.
- `\\textbf`, `\\emph`, `\\textit`, `\\texttt`, `\\textsc`, `\\textsf`, `\\underline`, `\\href`, `\\url`, and `\\verb`. `\\textsf` produces a `sans-serif` span.
- Basic escaped TeX punctuation, comments, common dashes/apostrophes, and TeX-style double quotes.
- Simple `\\newcommand`/`\\renewcommand`/`\\providecommand` definitions with zero through nine braced arguments when `latex_macros` is enabled. Expansion is non-executing and bounded by nesting, source-size, and expansion-count quotas.
- `\\includegraphics` references. Local files are embedded only when `ConversionContext` grants access to their canonical path; remote references remain references and are never fetched.
- Unknown commands become opaque `RawInline` nodes only when `raw_tex` is enabled. Unknown environments become `RawBlock`s only with that extension enabled; otherwise the input is rejected.

The parser rejects malformed/unclosed groups, math delimiters, environments, macro definitions, denied local image paths, and unsupported environments rather than invoking a TeX engine. Missing `\\input`/`\\include` targets are reported as errors; include expansion is not implemented. This intentionally differs from Pandoc 3.14, which warns and drops a missing `\\input` target.

## Extensions

| Extension | Default | Behavior |
| --- | --- | --- |
| `auto_identifiers` | on | Generates section identifiers; tested on and off. |
| `latex_macros` | on | Expands the supported simple user macros; tested on and off. |
| `raw_tex` | off | Preserves unknown commands/environments as opaque raw LaTeX; tested on and off. |
| `smart` | on | Enables TeX-style paired double-quote grouping. Dashes and apostrophes follow the observed LaTeX reader behavior with the extension enabled or disabled. |
| `ascii_identifiers`, `gfm_auto_identifiers`, `east_asian_line_breaks`, `empty_paragraphs`, `literate_haskell`, `task_lists` | off | Enabling any is rejected as unimplemented. |

Only the explicitly listed commands, environments and extension behavior are claimed. This is not a general TeX parser, a macro engine, or full Pandoc parity. In particular, user macro syntax beyond the supported `\\newcommand`-style form, package-defined macros, arbitrary preamble code, file inclusion, cross-references, bibliography processing, and complex tabular constructs are not supported.

## Differential fixtures

Independent source probes, Pandoc 3.14 snapshots, and reference diagnostics are in `crates/folio-formats/tests/compat/latex/reader/`. The `textsf.tex` probe pins `\\textsf` as a `sans-serif` span, including nested inline emphasis. The suite covers metadata, inline formatting, links, lists, nested environments, escaped percent, user macros, raw-TeX and macro extension toggles, aligned math, captioned tables, line breaks, TeX math delimiters, smart punctuation, identifiers, local images, empty/minimal input, malformed input, and unresolved includes.

Run the default reader cases and extension-specific cases with:

```sh
cargo run --locked --offline -p xtask -- compat reader latex \
  --pandoc /path/to/pandoc-3.14/bin/pandoc \
  --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

Extension overrides are separate reader names in the case selector (for example `latex+raw_tex`, `latex-latex_macros`, or `latex-smart`).
