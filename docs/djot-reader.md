# Djot reader compatibility boundary

The `djot` reader is a native, dependency-free parser and converter targeting
Pandoc 3.14's Pandoc-types 1.23.1.2 document model. It normalizes UTF-8 source
as Pandoc does (BOM and carriage-return removal, configurable tab expansion
with a four-column default or literal-tab preservation, and a final newline)
and rejects invalid UTF-8. Input and normalized expansion are bounded to
128 MiB. Relative references remain references; embedded `data:` images are
registered in the conversion context's media store. The reader supports both extensions that
Pandoc lists, `east_asian_line_breaks` and `sourcepos`.

The parser covers headings and sections, block quotes, nested and task lists,
definition lists, tables, captions, code and raw blocks, block/inline
attributes, reference definitions, footnotes, links/images, spans, symbols,
verbatim and raw inline sections, and soft/hard breaks. Its fixture corpus tests
adjacent attributed spans, reference links in nested lists, literal brace
escaping, malformed input recovery, and an independently authored field guide
against the checksum-pinned Pandoc 3.14 oracle. See
`crates/folio-formats/tests/compat/djot/reader/README.md` for fixture
provenance and per-feature coverage.

This is a compatibility adapter, not a promise of complete parity for
every metadata convention. With `sourcepos`, block ranges end where the
reference stops reading the block, which can be column 0 of a later line, and
an unmatched opener widens the ranges of the nodes after it, as in Pandoc.
Options are rejected rather than silently ignored. No reader path invokes
Pandoc.
