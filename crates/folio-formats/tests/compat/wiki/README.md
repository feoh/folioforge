# Wiki and forum format fixtures

All inputs here are original, written for Folioforge (CC0-1.0). None is copied
or adapted from Pandoc's test corpus or from a wiki engine's documentation.
Every file with `expected` in its name or directory is unmodified output of the
checksum-pinned Pandoc 3.14 executable in `compat/3.14/manifest.json`.

- `reader/constructs.FORMAT`: short probes of one format joined into one page:
  every construct, its nesting, and its malformed forms.
- `reader/extensions.FORMAT`: probes for the format's non-default extensions.
  The extension list is part of the expected file's name.
- `writer/*.json`: Pandoc JSON documents shared by all wiki and BBCode writers.
  `inlines`, `blocks`, `lists` and `tables` cover ordinary use, `edge-cases`
  covers empty and unusual nodes and attributes, and `escapes` covers text that
  looks like markup.
- `writer/expected/DOCUMENT.WRITER`: the text each writer has to produce.

`tests/wiki_formats.rs` checks these files without Pandoc. The same inputs are
differential cases in `compat/3.14/cases/`.
