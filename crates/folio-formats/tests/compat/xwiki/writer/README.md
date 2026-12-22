# XWiki writer fixture provenance

`field-notes.json` is an independently authored, fictional field-journal excerpt (not generated from Pandoc or another converter). It provides an ordinary heading, prose, emphasis, a labeled internal-style link, and a short bullet list. The expected output is the byte-for-byte output recorded by the differential conformance case `xwiki-field-notes`; it is compared against the pinned Pandoc 3.14 XWiki writer, not asserted through a round trip. `raw-html.json` separately records Pandoc's lossy fallback for an HTML raw inline node; a raw-block fallback is covered by the writer unit test.

`table-header.json` is an independently authored direct Pandoc JSON fixture with one header cell and one body cell. The pinned Pandoc 3.14 XWiki writer emits `|=Heading` and then `|Cell`, each followed by a newline, showing that `|=` is reserved for header cells. The XWiki writer case and unit test assert that exact distinction.
