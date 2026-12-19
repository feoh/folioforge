# EPUB reader probe provenance

The integration tests in `tests/epub_reader.rs` construct a small independently authored EPUB 3 package in memory. Its `container.xml` points to `book/package.opf`, whose manifest order differs from its spine order; the package includes a navigation document and two XHTML chapters. The tests pin container-to-OPF resolution, spine ordering, core Dublin Core metadata, chapter parsing, and a missing-rootfile diagnostic. No Pandoc templates, reference documents, or assets are included.

Oracle check performed with the checksum-verified Pandoc 3.14 binary at `~/.cache/pandoc314-odt/pandoc-3.14/bin/pandoc` (SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). A separately authored probe package was converted with `pandoc --from=epub --to=json`; Pandoc 3.14 represents OPF title/language/creator metadata as `MetaInlines`, and reads chapters from the spine. The check also showed Pandoc inserts source-filename spans into chapter output, which this bounded reader does not yet reproduce.

Known bounded gaps: EPUB2 NCX navigation is not read; EPUB3 nav is not converted to a table of contents; package-relative linked media resources and cross-chapter fragment rewriting are not yet imported/resolved. These are documented gaps rather than implicit support claims.
