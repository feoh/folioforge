# Djot reader compatibility fixtures

All `*.expected.json` files are captured with the checksum-pinned Pandoc 3.14
binary from `compat/3.14/manifest.json` (`pandoc -f djot -t json`). The ordinary
`field-guide.djot` source is independently authored for this suite, dedicated
to CC0 1.0 Universal, and is not adapted from a published work. The small
syntax probes are authored specifically to isolate parser behavior: adjacent
attributed spans, reference links in nested lists, soft and hard breaks,
literal braces, empty/minimal documents, and recovery from incomplete syntax.

Reader extension behavior is checked against Pandoc 3.14 for both the default
and `+east_asian_line_breaks` modes. `block-structure.djot` and
`delimiter-runs.djot` were written for Folioforge and are read with and without
`sourcepos`; the `gap-*.djot` files hold the small shapes of the known gaps.
`tab-options.djot` is an independently authored probe for inline tabs and
tabs inside fenced code with non-ASCII text; its default, width-2, width-8,
preserve and explicit-false snapshots pin the reader options. Direct-reader
tests also inject BOM/CRLF and check invalid-width bounds. The tests do not
claim support for metadata syntax or every Djot extension.

`no-break-spaces-and-quotes.djot` was written for Folioforge; its expected JSON is the output of the pinned Pandoc 3.14. It covers non-breaking spaces at the edges of text and quotation marks next to each other.
