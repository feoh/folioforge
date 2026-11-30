# Plain-text writer fixture

`field-notes.json` is an independently authored small operations note, not copied from Pandoc's source or test corpus. It exercises a heading, paragraph, nested emphasis, two list items, and a multiline code block. The JSON fixture is a hand-authored pandoc-types 1.23.1.2 document.

`field-notes.plain.txt` records plain output observed with the checksum-pinned Pandoc 3.14 executable in `compat/3.14/manifest.json`. The same JSON fixture is registered as independent `plain` and `ansi` writer cases in `compat/3.14/conformance-cases.json` and both pass the differential runner. ANSI escape bytes and visible text are asserted separately in the writer tests.

## Feature results and limits

| Feature | plain | ansi | Evidence |
| --- | --- | --- | --- |
| Headings, nested emphasis, list, multiline code | reference matched | reference matched (including ANSI SGR bytes) | `field-notes` cases |
| Empty/minimal documents, unsupported raw text fallback | unit tested | baseline formatting unit tested | `plain::tests` |
| Unicode-width CJK cells, long links, notes; auto/none/preserve wrapping | unit probed under all modes | style reset probe; shared layout is used | `links_notes_and_cjk_tables_render_under_each_wrap_mode` |
| `--wrap`, `--columns`, `-s/--standalone` plumbing | parsed and applied through output `FormatOptions` | same | `folio-cli` option test |
| Format extensions | Plain's writer extension list is not registered; overrides are rejected rather than silently ignored. ANSI's `east_asian_line_breaks` is likewise not registered yet. | same | pinned manifest lists defaults; no on/off compatibility case is claimed |

The required complex probes are currently unit-only, not differential cases. Default `standalone` has no template implementation in the plain writer; it is carried through the shared output options surface for template-aware work. Pinned reference parity for wrap-mode variations and extension toggles remains a limitation.
