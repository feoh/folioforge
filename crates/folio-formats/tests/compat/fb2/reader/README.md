# FB2 reader compatibility fixture

`field-survey.fb2` is an independently authored, fictional field notebook for
Folioforge, released under CC0-1.0. The XML, prose, names, and identifiers were
written for this test and are not copied from Pandoc's test corpus or from a
published FictionBook. Its ordinary FictionBook structure covers title
metadata and annotation, the primary body and a notes body, a note reference,
inline emphasis/strong/subscript markup, an external link, a referenced chart,
and embedded cover/chart PNG binaries.

`field-survey.expected.json` is the complete JSON output captured from the
checksum-pinned Pandoc 3.14 executable listed in `compat/3.14/manifest.json`
(archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`,
binary SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`):

```sh
/tmp/pandoc-3.14/bin/pandoc -f fb2 -t json field-survey.fb2 > field-survey.expected.json
```

The registered case is `fb2-reader-field-survey` in
`compat/3.14/cases/`; it compares the complete JSON AST and
metadata with the differential compatibility runner. `tab-options.fb2` probes an inline `<code>` tab at the default width, widths 2/8, preserve mode, and explicit-false width-8; its complete expected ASTs come from the same pinned binary. The direct-reader integration test also injects BOM/CRLF and rejects a zero tab stop.

`structure.fb2` was written for Folioforge; nothing in it comes from Pandoc's tests or another project. The expected JSON was produced by the checksum-pinned Pandoc 3.14 with `-f fb2 -t json`.
