# CommonMark-family reader probes

Every `*.expected.json` file here is the direct `-f <format> -t json` output of the official Pandoc 3.14 binary from the checksum-pinned archive recorded in `compat/3.14/manifest.json` (archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`). All Markdown inputs were written for Folioforge; none are copied from Pandoc, the CommonMark spec or GitHub.

| Input | Snapshots | What it pins |
| --- | --- | --- |
| `independent-commonmark.md` | `independent-{commonmark,commonmark_x,gfm}.expected.json` | Synthetic probe: bare URI autolink, nested emphasis, task-list markers, pipe table with an escaped embedded pipe, raw inline HTML and strikeout under each profile. GFM alone autolinks bare URIs; CommonMark leaves tables, task markers and `~~` as text. |
| `harborlight-readme.md` | `harborlight-readme-{commonmark,commonmark_x,gfm}.expected.json` | Ordinary real-world document: an operator README for a fictional log-shipping daemon, authored for this repository in the style of typical open-source project READMEs. YAML front matter, fenced/indented code, aligned pipe table, footnote, loose ordered list with nested fences, nested bullets, reference link with title, task list, HTML comment and `<details>` blocks, backslash hard break and entities. CommonMark reads the front matter as a thematic break plus a setext heading. |
| `extension-probe.md` | `extension-probe-{commonmark,commonmark_x,gfm}.expected.json` | Constructs that are only recognized with an extension: metadata, smart punctuation, bare URIs and emails, strikeout, sub/superscript, dollar and GFM math, task lists, pipe tables, alerts, footnotes, auto identifiers (with a duplicate heading and an explicit `{#id}`), emoji, heading/inline/block/code attributes, bracketed spans, fenced divs, raw attributes, definition lists, roman and parenthesized letter lists, implicit header references, raw HTML and an embedded `data:` image. |
| `extension-probe.md` | `extension-probe-<format>-flipped.expected.json` | The same input with every implemented extension inverted from the profile default (exact format strings are in `commonmark_reader.rs`), proving each switch is honored in both directions. These run in `cargo test`. |
| `layout-overrides.md` | `layout-overrides-{default,enabled}.expected.json` | `commonmark_x` and `commonmark_x+ascii_identifiers+hard_line_breaks+implicit_figures`: Unicode and ASCII slugs, duplicate and empty derived IDs, line breaks inside emphasis, and when an image does or does not become a figure. |
| `wikilinks.md` | `wikilinks-{default,after,before}.expected.json` | `commonmark_x` with neither, either or both wikilink modes: title/target order, precedence, entity decoding, literal inline markup, attributes, multiline labels and unclosed link recovery. |
| `east-asian-breaks.md` | `east-asian-breaks-{off,on}.expected.json` | `commonmark` with default and enabled East Asian line-break handling: across a multiline heading and emphasis, between narrow or wide characters, and alongside hard breaks. |
| `east-asian-metadata.md` | `east-asian-metadata.expected.json` | `commonmark_x+east_asian_line_breaks`: metadata is filtered too, but curly quotes prevent a neighboring soft break from being removed. |
| `rebase-paths.md` | `rebase-paths-{off,on}.expected.json` | `commonmark_x+wikilinks_title_after_pipe` with `rebase_relative_paths` off and on. The snapshots pass the input path relative to the repo root; the differential runner compares fresh outputs using the same absolute path on both sides. Relative reference and image paths change, while metadata, fragments, and wikilinks do not. |
| `empty.md` | `empty.expected.json` | Empty input yields no blocks and no metadata for all three profiles. |
| `truncated-link.md` | `truncated-link-{commonmark,commonmark_x,gfm}.expected.json` | Non-fatal recovery from an unterminated inline link. |
| `malformed-yaml.md` | `malformed-yaml-commonmark.expected.json` | An unterminated YAML flow sequence. CommonMark treats it as text; `commonmark_x` and `gfm` fail (exit 64 in both) with `unterminated flow sequence`, recorded as error cases in `compat/3.14/cases/`. |
| `sourcepos-probe.md` | `sourcepos-probe.expected.json` | Focused Pandoc 3.14 oracle for `commonmark_x+sourcepos`: a named input path, attributed heading and image, nested inline formatting/link, quoted multiline soft break, and blank-terminated blocks. It records file-prefixed half-open ranges, per-token `wrapper` spans, native attribute placement, and the empty position on the soft break. |
| `sourcepos-{blocks,extensions,tabs-crlf}.md` | `sourcepos-*[.<format>].expected.json` | `sourcepos` in each profile: every block and inline type, escapes, entities, multi-byte text, tables with escaped bars, lazy lines, nested lists, notes, definition lists, and preserved tabs with CRLF. |
| `sourcepos-first-input.md` | `sourcepos-two-inputs.expected.json`, `two-inputs-preserve-tabs.expected.json` | A first input without a final line end, read before `sourcepos-blocks.md`: ranges name their input, and a preserved-tab run does not complete the last line. |
| `list-input.md`, `blank-lines-input.md` | `list-before-blank-input.expected.json` | A list at the end of one input before an input of blank lines (a recorded gap). |

The `sourcepos-probe` snapshot was generated with the named fixture path, so its `data-pos` values include `sourcepos-probe.md@`; stdin has no filename prefix. Regenerate it only with the pinned binary, for example:

```sh
/path/to/pandoc-3.14/bin/pandoc -f commonmark_x+sourcepos -t json sourcepos-probe.md > sourcepos-probe.expected.json
```

Regenerate another snapshot only with the pinned binary, for example:

```sh
/path/to/pandoc-3.14/bin/pandoc -f gfm -t json harborlight-readme.md > harborlight-readme-gfm.expected.json
```
