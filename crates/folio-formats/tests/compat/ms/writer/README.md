# ms writer compatibility fixtures

`field-notes.md` is an independently authored Folioforge fixture (MIT OR Apache-2.0, like the repository), not copied from Pandoc's source or test corpus. It models a short river-survey report and exercises metadata, a heading/internal link, an external link, emphasized text, a footnote, nested lists, a captioned aligned table, inline math, and literal leading roff request characters in prose and code.

`field-notes.json` is the direct JSON output for that Markdown source from the checksum-pinned Pandoc 3.14 Linux amd64 executable recorded in `compat/3.14/manifest.json` (SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`). `empty.json`, `raw-html.json`, and `leading-plain.json` are small authored Pandoc JSON ASTs for the empty-document, unsupported-raw-HTML, and request-safe top-level `Plain` probes. The conformance cases compare fragment output with Pandoc 3.14, including explicit `groff` and `pdfroff` link-macro modes.

Observed behavior and limits:

- Fragment, headings, styled inline text, footnotes, nested lists, aligned `tbl` tables, inline/display equations, leading `.`/apostrophe protection, and HTML raw-block omission are checked with the pinned writer.
- The pinned writer emits `.pdfhref` macros only when `--pdf-engine` is supplied. For this fixture, `groff` and `pdfroff` produce the same bytes; both modes are independently pinned and compared.
- `--standalone` is supported with an independently authored minimal ms title shell. It does not reproduce Pandoc's generated default macro/settings preamble, so this mode is not claimed byte-compatible. No PDF engine is launched; the option only selects emitted link macros.
- Automatic paragraph wrapping and `--columns` parity, images, complex eqn notation, custom ms template behavior, and metadata variables beyond title/author/date remain outside this partial adapter.
