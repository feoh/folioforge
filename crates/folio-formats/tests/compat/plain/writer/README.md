# Plain-text writer fixture

`field-notes.json` is an independently authored small operations note, not copied from Pandoc's source or test corpus. It exercises a heading, paragraph, nested emphasis, two list items, and a multiline code block. The JSON fixture is a hand-authored pandoc-types 1.23.1.2 document.

`field-notes.plain.txt` records plain output observed with the checksum-pinned Pandoc 3.14 executable in `compat/3.14/manifest.json`. The same JSON fixture is registered as independent `plain` and `ansi` writer cases in `compat/3.14/cases/` and both pass the differential runner. `footnote.json` and `footnote.plain.txt` independently record Pandoc 3.14's inline note marker and appended footnote body; that fixture is now a registered differential writer case. `blockquote.md` is an independently authored one-paragraph quote; its JSON and plain output were captured from the pinned oracle and added as a plain-writer differential case. ANSI blockquote behavior is not changed or claimed by this case.

## Feature results and limits

| Feature | plain | ansi | Evidence |
| --- | --- | --- | --- |
| Headings, nested emphasis, list, multiline code | reference matched | reference matched (including ANSI SGR bytes) | `field-notes` cases |
| Empty/minimal documents | unit tested | baseline formatting unit tested | `plain::tests` |
| HTML raw inline/block fallback | Pandoc lossy behavior matched | Pandoc lossy behavior matched | `raw-html-fallback` cases |
| Unicode-width CJK cells, long links, notes; auto/none/preserve wrapping | unit probed under all modes | style reset probe; shared layout is used | `links_notes_and_cjk_tables_render_under_each_wrap_mode` |
| Inline footnote marker and appended footnote body | Pandoc 3.14 differential | unit-level coverage | `footnote` case |
| Image alt fallback and target omission | bracketed alt text | `[image: alt]`, no target | `image` case |
| One-paragraph blockquote prefix | two-space indentation matches Pandoc 3.14 | not changed by this slice | plain `blockquote` case |
| `--wrap`, `--columns`, `-s/--standalone` plumbing | options applied; minimal bundled standalone template and metadata overrides match | options applied; standalone requires an explicit template | CLI and standalone conformance cases |
| Format extensions | Plain's writer extension list is not registered; overrides are rejected rather than silently ignored. ANSI's `east_asian_line_breaks` is likewise not registered yet. | same | pinned manifest lists defaults; no on/off compatibility case is claimed |

`image.json` is a minimal image-alt probe; the ANSI differential case verifies Pandoc's `[image: alt]` fallback and omission of the image target, while plain retains its bracketed alt text. CJK table, long-link, note, and wrap-mode combinations remain unit probes rather than separate differential cases. ANSI standalone currently requires an explicit template because Pandoc uses a distinct centered title layout; `east_asian_line_breaks` and writer extension toggles remain unregistered and are reported as unsupported.

`figure-images.json` and `rich-cells.json` are original probes. The first covers which text plain shows for an image in a figure: the caption when neither the figure nor the image has attributes, as in Markdown's implicit figures, and the image's own description otherwise. The second covers partly given column widths, code and nested tables in cells, and an empty table header.
