# T2T writer oracle fixtures

`probe.md` is an original, independently authored test document created for Folioforge on 2026-11-29, licensed CC0-1.0. It tests title/author/date header metadata, ordinary paragraphs, inline marks, a link, nested and ordered lists, a verbatim block, and a simple table. `probe.json` is the Pandoc-types JSON conversion of that source. `probe.t2t` and `probe-standalone.t2t` are pinned outputs of the official Pandoc 3.14 writer.

Oracle tool: `/tmp/folioforge-pandoc314/pandoc-3.14/bin/pandoc` (Pandoc 3.14, Linux amd64); archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`. Reproduce with `pandoc --from=json --to=t2t probe.json` and add `--standalone` for the second output.

`lossy.json` is an independently authored AST probe for literal markup markers and raw-block fallback; `lossy.t2t` is its pinned Pandoc 3.14 output. The writer intentionally has a partial AST mapping: notes are not emitted; attributes, list numbering styles, table spans/alignment/captions and several rich constructs are not represented. Unsupported node behavior can be lossy rather than invoking an external converter. Normal writing is entirely in-process.
