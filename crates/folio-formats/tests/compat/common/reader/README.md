# CommonMark-family reader probes

`independent-commonmark.md` is an independently authored synthetic documentation snippet. It covers bare URI autolinking, nested emphasis, GFM task-list markers, a pipe table with an escaped embedded pipe, raw inline HTML, and strikeout syntax. The adjacent `*.expected.json` snapshots are direct `-f <format> -t json` outputs from the official Pandoc 3.14 binary in the checksum-pinned archive at `compat/3.14/manifest.json` (archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`).

`truncated-link.md` and its three snapshots record Pandoc 3.14's non-fatal recovery from an unterminated inline link. Empty input is covered by `commonmark_reader.rs` for all profiles.

Each profile is also covered by `commonmark_reader.rs` and the registered `xtask compat reader <format>` route. The fixture verifies that extension defaults remain profile-specific: GFM alone autolinks bare URIs; `commonmark_x` and GFM parse pipe tables, task list markers and strikeout; CommonMark leaves these constructs as ordinary text/list content. The escaped pipe remains a literal cell character in table-enabled profiles.
