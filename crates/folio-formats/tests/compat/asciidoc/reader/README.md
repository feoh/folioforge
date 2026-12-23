# AsciiDoc reader fixtures

These fixtures are independently authored compatibility probes, not copied
from Pandoc or an AsciiDoc implementation. The corresponding `*.expected.json`
files were captured from the checksum-pinned Pandoc 3.14 oracle with
`-f asciidoc -t json`; `image.adoc` is a resource-side-table test and has no
separate JSON snapshot.
The fixtures cover empty/minimal input, an ordinary document, source and styled
delimited blocks, a table, anchored references, escaped attribute references,
bounded local includes, a local SVG resource, and identifier/East-Asian extension variants. The include snapshot is captured using a relative
input path; the conformance runner compares both implementations in the same
working directory and verifies the resolved absolute include path dynamically.

`phrases.adoc`, `structure.adoc` and `tables.adoc` combine the behavior that
differs most from Asciidoctor: phrase boundaries, block and list nesting,
fallback to text for malformed blocks, and cell styles and spans. See
`docs/asciidoc-reader.md` for the grammar notes and resource limits.
