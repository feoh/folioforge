# OPML reader fixture provenance

`opml-probe.opml` is an independently authored OPML 2.0 input (not generated from an AST). It exercises OPML title, owner, and `dateModified` metadata, nested outlines, entity decoding, Pandoc's smart punctuation and quote handling, and HTML markup in `_note`. `opml-probe.expected.json` is the complete `pandoc -f opml -t json` output from the pinned Pandoc 3.14 executable (`/tmp/pandoc-3.14/bin/pandoc`). The expected JSON is committed as a complete value and is compared structurally by `tests/opml_reader.rs`.
