# Plain-text writer fixture

`field-notes.json` is an independently authored small operations note, not copied from Pandoc's source or test corpus. It exercises a heading, paragraph, nested emphasis, two list items, and a multiline code block. The JSON fixture is a hand-authored pandoc-types 1.23.1.2 document.

`field-notes.plain.txt` records plain output observed with the checksum-pinned Pandoc 3.14 executable in `compat/3.14/manifest.json`. The same JSON fixture is registered as independent `plain` and `ansi` writer cases in `compat/3.14/conformance-cases.json` and both pass the differential runner. ANSI escape bytes and visible text are asserted separately in the writer tests.

## Feature results and limits

| Feature | plain | ansi | Evidence |
| --- | --- | --- | --- |
| Headings, nested emphasis, list, multiline code | reference matched | reference matched (including ANSI SGR bytes) | `field-notes` cases |
| Empty/minimal documents | unit tested | baseline formatting unit tested | `plain::tests` |
| HTML raw inline/block fallback | Pandoc lossy behavior matched | Pandoc lossy behavior matched | `raw-html-fallback` cases |
| Unicode-width CJK cells, long links, notes; auto/none/preserve wrapping | unit probed under all modes | style reset probe; shared layout is used | `links_notes_and_cjk_tables_render_under_each_wrap_mode` |
| `--wrap`, `--columns`, `-s/--standalone` plumbing | options applied; minimal bundled standalone template and metadata overrides match | options applied; standalone requires an explicit template | CLI and standalone conformance cases |
| Format extensions | Plain's writer extension list is not registered; overrides are rejected rather than silently ignored. ANSI's `east_asian_line_breaks` is likewise not registered yet. | same | pinned manifest lists defaults; no on/off compatibility case is claimed |

CJK table, long-link, note, and wrap-mode combinations remain unit probes rather than separate differential cases. ANSI standalone currently requires an explicit template because Pandoc uses a distinct centered title layout; `east_asian_line_breaks` and writer extension toggles remain unregistered and are reported as unsupported.
