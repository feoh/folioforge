# Vimwiki reader probes

Every `*.wiki` file in this directory was hand-authored for Folioforge and is released under CC0-1.0; none is copied or adapted from vimwiki's documentation, Pandoc's test suite, or any third-party wiki. Each adjacent `*.expected.json` is the unmodified `pandoc -f <format> -t json <file>` output of the official Pandoc 3.14 binary from the checksum-pinned archive in `compat/3.14/manifest.json` (archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`). Pandoc printed no warnings and exited 0 for every fixture.

| Fixture | Format | What it isolates |
| --- | --- | --- |
| `ordinary.wiki` | `vimwiki` | Independently authored real-world page (home-server maintenance notes): `%title`/`%date` metadata, a `%%` comment, headings, a nested task list, local and anchored wiki links, a header-separated table, a `{{{sql` block, a definition list, a `:security:` tag, `TODO:`, a bare URL and e-mail address, inline math, a rule, emphasis and strikeout. Expected outcome: complete AST equality, including metadata. |
| `heading-ids.wiki` | `vimwiki` | Header identifiers are the stringified header text (formatting and tags flattened, duplicates kept verbatim); indented headers get `justcenter`; empty headers get `section`, `section-1`; level 7 and unclosed headers stay paragraph text. |
| `identifier-extensions.wiki` | `vimwiki` | Non-ASCII header text and empty headers. Pandoc output is byte-identical with any combination of `+ascii_identifiers`/`+gfm_auto_identifiers`; `vimwiki_reader.rs` checks each combination against this one snapshot. |
| `local-links.wiki` | `vimwiki` | Link targets kept separate from labels: plain, `#anchor`, same-page anchor, directory, labelled, `local:` → `file:` (anchor preserved), `diary:` → `diary/`, external URIs without the `wikilink` class, and an unknown scheme that stays a wiki link. |
| `task-lists.wiki` | `vimwiki` | `[ ]`, `[.]`, `[o]`, `[O]`, crossed `[X]` and rejected `[-]` markers as `done0`–`done4`/`rejected` spans, nested and ordered task items, and lowercase `[x]` left as text. |
| `preformatted.wiki` | `vimwiki` | `{{{` blocks: no attributes, a syntax word plus `class`/`id`/key-value attributes, tab expansion inside code, an indented fence with an indented trailing close, a kept leading blank line, and an empty block. |
| `nested.wiki` | `vimwiki` | The probes above combined: metadata, headings with duplicate text, a task list whose nested item contains a fenced block and continuation text, an ordered sublist with an external link, and an indented block quote with a wiki link. |
| `literal-adjacent.wiki` | `vimwiki` | Literal text and markup glued to links (`before[[x]]after`, `*[[x]]*`, `` `c`[[x]] ``, `[[x]]*lit*`), `*not bold*text` staying literal, an unbalanced `[[Half]link]]`, and a struck link. |
| `empty-list-item.wiki` | `vimwiki` | An empty bullet item (`* ` → `[]`), a marker without a following space (paragraph text), and an empty task item (span only). |
| `media-math-markers.wiki` | `vimwiki` | Images (bare, `local:` with a formatted caption, and with an attribute list, where Pandoc drops a quoted `class` value containing a space), `{{$` display math with and without an `%align%` environment, roman and letter list markers, and an indented table that continues the last list item inside a `center` Div. |
| `minimal.wiki` | `vimwiki` | One line of text. |
| `empty.wiki` | `vimwiki` | Zero bytes; the reference returns an empty document. |
| `malformed.wiki` | `vimwiki` | Truncated/ambiguous input: a mismatched header close, unterminated `[[`, `{{` and `{{{` constructs, a broken table row and unclosed emphasis. Pandoc recovers without an error by reading everything as one paragraph; Folioforge must match that recovery exactly. |
| `east-asian.wiki` | `vimwiki+east_asian_line_breaks` | Soft breaks between two wide characters are dropped (also in metadata); the `-east_asian_line_breaks` default is checked by `vimwiki_reader.rs`. |
| `empty-heading.wiki` | `vimwiki-auto_identifiers` | Empty headers keep an empty identifier when `auto_identifiers` is off; the default (on) is checked by `vimwiki_reader.rs`. |

Trailing spaces in `empty-list-item.wiki` and `preformatted.wiki`, and the seven-`=` header in `heading-ids.wiki`, are deliberate. The directory's `.gitattributes` keeps `git diff --check` from flagging them.

All fixtures except the last two are registered in `compat/3.14/conformance-cases.json` and run by `cargo run -p xtask -- compat reader vimwiki`. The runner's reader route always passes `--from=vimwiki`, so the two extension-variant snapshots are compared in `crates/folio-formats/tests/vimwiki_reader.rs` through the registry with the same ordered extension overrides.
