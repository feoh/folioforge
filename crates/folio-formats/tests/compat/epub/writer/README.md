# EPUB writer slice fixture provenance

`ordinary.json` is an independently authored Pandoc JSON document with one ordinary paragraph. It is deliberately small enough to isolate the initial EPUB 3 single-chapter package path; it is not a full EPUB writer compatibility suite.

Oracle command (run with the checksum-verified Pandoc 3.14 executable):

```sh
/home/feoh/.cache/pandoc314-odt/pandoc-3.14/bin/pandoc --from=json --to=epub3 crates/folio-formats/tests/compat/epub/writer/ordinary.json --output=/tmp/folioforge-epub-oracle.epub
/home/feoh/.cache/pandoc314-odt/pandoc-3.14/bin/pandoc --from=epub --to=json /tmp/folioforge-epub-oracle.epub
```

Executable SHA-256: `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`. Pinned archive SHA-256: `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`.

Pandoc 3.14's EPUB3 round-trip output contains a chapter-source `Span`, a section `Div` with an empty `Header`, and the paragraph. It also inserts a run-specific date and UUID. The current bounded writer slice is registered under `epub` and emits a deterministic EPUB3 package with the paragraph in one XHTML spine item, required stored `mimetype`, package document and navigation document. It does not yet match Pandoc's generated identifier/date, chapter source-span/section shape, document metadata, media, the `epub3` CLI alias, EPUB2 profile, or multi-chapter behavior. Those are explicit residual gaps, not claims of complete EPUB parity.
