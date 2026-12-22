# EPUB writer slice fixture provenance

`ordinary.json` is an independently authored Pandoc JSON document with one ordinary paragraph. `two-chapters-cross-link.json` is an independently authored Pandoc JSON document with two level-one sections, an emphasized second heading, and a link from the first section to the second. Both are small probes, not a full EPUB writer compatibility suite.

Oracle command (run with the checksum-verified Pandoc 3.14 executable):

```sh
/home/feoh/.cache/pandoc314-odt/pandoc-3.14/bin/pandoc --from=json --to=epub3 crates/folio-formats/tests/compat/epub/writer/ordinary.json --output=/tmp/folioforge-epub-oracle.epub
/home/feoh/.cache/pandoc314-odt/pandoc-3.14/bin/pandoc --from=epub --to=json /tmp/folioforge-epub-oracle.epub
/home/feoh/.cache/pandoc314-odt/pandoc-3.14/bin/pandoc --from=json --to=epub3 crates/folio-formats/tests/compat/epub/writer/two-chapters-cross-link.json --output=/tmp/folioforge-epub-two-chapters.epub
unzip -p /tmp/folioforge-epub-two-chapters.epub EPUB/text/ch001.xhtml
```

Executable SHA-256: `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`. Pinned archive SHA-256: `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`.

Pandoc 3.14's EPUB3 output for `two-chapters-cross-link.json` places the sections in `EPUB/text/ch001.xhtml` and `ch002.xhtml`, rewrites the cross-chapter link to `ch002.xhtml#second`, and includes both section anchors in navigation. The emphasized second heading remains emphasized in its navigation label. Output also inserts a run-specific date and UUID. The bounded writer slice implements deterministic level-one-header splitting and relative cross-chapter links while retaining its minimal package format; it does not yet match Pandoc's generated identifier/date, metadata, title page, stylesheet, chapter-source span/section shape, exact file names, media, the `epub3` CLI alias, or EPUB2 profile. These are explicit residual gaps, not claims of complete EPUB parity.
