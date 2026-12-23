# OPML reader fixture provenance and supported HTML notes

`opml-probe.opml` is an independently authored OPML 2.0 input (not generated from an AST). It exercises OPML title, owner, and `dateModified` metadata, nested outlines, entity decoding, Pandoc's smart punctuation and quote handling, and HTML markup in `_note`. `opml-probe.expected.json` is the complete JSON output from the pinned Pandoc 3.14 executable and is compared structurally by `tests/opml_reader.rs`.

`empty.opml` is a zero-byte input. `body-root.opml` is the rootless OPML shape `<body><outline text="x"/></body>` (it has no enclosing `<opml>` element). Their expected JSON snapshots were captured directly from the pinned Pandoc 3.14 executable with `--from=opml --to=json`; those snapshots are checked into this directory, referenced by the unit tests, and included as registered reader conformance cases. The oracle was `/tmp/folioforge-pandoc-3.14/bin/pandoc`, reporting `pandoc 3.14`, SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`. Its official archive `/tmp/pandoc-3.14-linux-amd64.tar.gz` has SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`.

The snapshot commands were:

```sh
printf '' | /tmp/folioforge-pandoc-3.14/bin/pandoc --from=opml --to=json
printf '<body><outline text="x"/></body>' | /tmp/folioforge-pandoc-3.14/bin/pandoc --from=opml --to=json
```

`tab-options.opml` contains a literal tab in an outline attribute. Pandoc 3.14 produces the same AST with default, width-2, preserve, and explicit-false/width-8 options, so the CLI accepts the tab switches as no-ops for OPML. Its expected snapshot is checked through the compatibility cases.

OPML `_note` markup uses a deliberately small tag-handling subset; this is not a general HTML parser. The block-level tags are `p`, `div`, `ul`, `ol`, `li`, `blockquote`, and `h1` through `h6`. For these, any accumulated inline text is emitted as a `Plain` block before the exact tag text is emitted as an `html` `RawBlock`. Every other tag name, including unrecognized names, is preserved verbatim as an `html` `RawInline` in the containing `Plain` block. Tag-end detection respects single- and double-quoted attributes so a `>` inside an attribute does not prematurely end the tag. Text that contains `<` without a closing `>` is retained as ordinary note text. No other HTML structure is interpreted or normalized.

`html-titles-markdown-notes.opml` was written for Folioforge; nothing in it comes from Pandoc's tests or another project. The expected JSON was produced by the checksum-pinned Pandoc 3.14 with `-f opml -t json`.

`note-abbreviations.opml` was written for Folioforge; its expected JSON is the output of the pinned Pandoc 3.14. It covers the shorter list of abbreviations in notes.
