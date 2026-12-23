# XML AST reader fixture provenance

`ordinary.xml` is an independently authored Folioforge fixture (CC0-1.0), not copied or adapted from Pandoc or another corpus. Its complete expected output was captured without editing from the checksum-pinned Pandoc 3.14 binary:

```sh
/tmp/pandoc-3.14/bin/pandoc --from=xml --to=json crates/folio-formats/tests/compat/xmlast/reader/ordinary.xml
```

The captured stdout is `ordinary.expected.json`. The Rust unit test also decodes that checked-in JSON and compares it to the reader's document. `xtask compat reader xml` compares the reader's JSON output with the same pinned Pandoc command.

XML `<Image>` references are passed through `ConversionContext::resolve`: allowed local files and data URIs are embedded in the context's SHA-256 resource store and exposed through document media references, but the AST retains the original `src` string byte-for-byte (as the ordinary Pandoc compatibility oracle requires). Remote references are never fetched. Missing or disallowed local files remain as original targets and emit a resource warning. Invalid data URIs and resource/quota failures are conversion errors rather than silently becoming unresolved images.

`tests/fixtures/xmlast/images.xml` and `local.png` are focused, independently authored resolution fixtures (CC0-1.0), not Pandoc-derived. The local bytes are `local-image-bytes\n`; the data URI decodes to `inline-image`. The test pins SHA-256 digests for both payloads and asserts two distinct resources are registered.

`tab-options.xml` records a tab inside a native AST `CodeBlock`. The pinned
Pandoc 3.14 oracle collapses it to a single space at default and width 2, expands
it to five spaces at width 8, and retains the literal tab with
`--preserve-tabs`; `--preserve-tabs=false` restores width-8 expansion. The
registered cases and direct-reader test capture these outcomes plus BOM, CRLF,
and invalid-width handling.

`whitespace-spans-and-citations.xml` was written for Folioforge; nothing in it comes from Pandoc's tests or another project. The expected JSON was produced by the checksum-pinned Pandoc 3.14 with `-f xml -t json`.
