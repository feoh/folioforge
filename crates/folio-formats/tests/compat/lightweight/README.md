# Lightweight markup fixtures

Original documents written for Folioforge, covered by the repository license.
None is copied from Pandoc or its test suite.

- `writer/*.json`: document-model JSON grouped by inlines, blocks, lists and
  tables. Every reStructuredText, Org, AsciiDoc, Muse, Textile, txt2tags, Djot
  and Haddock writer case reads the same four files.
- `reader/*`: small sources in each reader's own syntax, one feature per file.
  `*.expected.json` is the pinned Pandoc 3.14 output for that source.
