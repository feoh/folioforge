# LaTeX reader fixtures

These source files are independently authored probes. Their `*.expected.json`
outputs were captured from the checksum-pinned Pandoc 3.14 oracle using
`-f latex -t json`; they are not copied from an implementation. `ordinary.tex`
provides the real-world-style field-note fixture. `required.tex` tests nested
environments, escaped percent, bold command arguments, a user macro, aligned
display math, a captioned tabular, and an unknown raw command. Its separate
snapshots pin `raw_tex` and `latex_macros` on/off behavior. `smart.tex` pins smart punctuation
and its disabled behavior; `image.tex` pins a local image reference and has a
small independently authored SVG asset. Empty, minimal, and truncated inputs
have their own reference outputs/diagnostics. `whitespace.tex` pins hard line
breaks and inline/display math delimiters. `comments.tex` pins comments inside
braced arguments and environments, including comment text resembling a closing
environment marker. `tab-stop.tex` pins tabs inside a verbatim environment at
default and 2/8-column stops, literal preservation, explicit false, and a
non-ASCII column boundary; the expected JSON is captured with the pinned
Pandoc 3.14 binary (`c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`).

`unresolved-input.tex` pins a missing `\input` file, which both tools report as a
warning and leave out.

`structure.tex`, `inlines.tex`, `macros.tex`, `tables.tex`, `lists.tex`,
`floats.tex`, `code.tex`, `citations.tex` and `raw-tex.tex` (read with
`latex+raw_tex`) are Folioforge-authored documents, one per area of the reader.

`number-by-chapter.tex` and `heading-numbers.tex` (numbers that references show
with chapters and parts), `latin-1.tex` (a file in that encoding),
`environments-left-open.tex` (environments that an
unknown one opens but does not close) and `listings-over-lines.tex` were
written for Folioforge in the same way.

See `docs/latex-reader.md` for what the reader covers and its limits.

`empty-description.tex` and `grouped-definitions.tex` were written for Folioforge; their expected JSON is the output of the pinned Pandoc 3.14. They cover a description list without items and definitions inside groups of the preamble with and without `latex_macros`.
