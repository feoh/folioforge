# EPUB reader probe provenance

The integration tests in `tests/epub_reader.rs` construct a small independently authored EPUB 3 package in memory. Its `container.xml` points to `book/package.opf`, whose manifest order differs from its spine order; the package includes a navigation document and two XHTML chapters. The tests pin container-to-OPF resolution, spine ordering, core Dublin Core metadata, chapter parsing, source-filename spans, and a missing-rootfile diagnostic. No Pandoc templates, reference documents, or assets are included.

`sample.epub` is a separate, independently authored minimal EPUB3 archive used by `compat/3.14/cases/epub.reader.json`. It has two spine chapters whose order differs from manifest order, stable metadata, no linked resources, and a source filename span before each chapter; its expected JSON was produced by the checksum-verified Pandoc 3.14 oracle. `linked-image.epub` is a second independently authored package with a single manifested PNG; its XHTML uses `../images/cover.png`, which Pandoc normalizes to `images/cover.png`. The reader imports that package-relative asset into the document media store under the same logical path, with the PNG bytes verified directly by the reader test.

Oracle check performed with the checksum-verified Pandoc 3.14 binary at `/home/feoh/.cache/pandoc314-odt/pandoc-3.14/bin/pandoc` (SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`) and archive `/home/feoh/.cache/pandoc-3.14-linux-amd64.tar.gz` (SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`). A separately authored EPUB3 probe with a nested chapter path was converted with `pandoc --from=epub --to=json`. Pandoc 3.14 represents OPF title/creator metadata as `MetaInlines`, reads chapter content from the spine, emits no navigation labels or TOC blocks from the EPUB3 nav document, and prefixes each chapter's content with an empty paragraph containing an empty `Span` whose identifier is the chapter XHTML basename (for example, `chapter-source.xhtml`). Repeating the probe with the XHTML nested below `OPS/text/` produced the same basename identifier, confirming the span is the source filename rather than the href's directory.

`cross-chapter.epub` is an independently authored two-chapter probe with one relative link from the first chapter to an explicit heading identifier in the second, plus a same-chapter fragment link. Pandoc 3.14 prefixes explicit chapter identifiers with the XHTML basename and rewrites both links to that namespaced fragment; the compatibility case captures this output.

`subject-metadata.epub` is an independently authored EPUB3 package with two distinct OPF `dc:subject` values. The checksum-verified Pandoc 3.14 oracle emits these as a `subject` `MetaList` in reverse document order, so the reader compatibility case records both the metadata shape and ordering. The focused reader test independently checks the resulting metadata values.

`truncated.epub` is a zero-byte malformed package used to pin Pandoc 3.14's `not enough bytes` extraction error. The reader returns a format error without panicking and normalizes the package-open diagnostic for archives shorter than the ZIP end-of-central-directory minimum.

The following packages are Folioforge-authored probes for the rest of the reader. Their expected JSON was produced by the same Pandoc 3.14 executable with `pandoc --from=epub --to=json`:

- `notes.epub`: `epub:type="noteref"` links, `footnote` and `rearnote` elements inside and outside note sections, repeated, missing and unreferenced notes, and a reference into another chapter.
- `notes-with-roles.epub`: notes marked with ARIA roles as well, whose links back to the text are dropped.
- `marked-sections.epub`: chapters, title pages, tables of contents, landmarks and other marked sections.
- `links-and-identifiers.epub`: identifiers on every kind of element, links within and between chapters, escaped paths and an image.
- `metadata-fields.epub`: repeated Dublin Core fields, entity references, CDATA and nested markup.
- `spine-items.epub`: a cover image, images and other media in the spine, a navigation document, non-linear and repeated items.
- `alternatives.epub`: `epub:switch` with MathML and default content, and attributes that keep or lose their `epub:` names.

Known gaps: the contents of a table that is itself marked as a footnote, and warnings about references to missing notes.

`extensions.epub` was written for Folioforge. It has one passage for each extension of the reader; the `extensions-*.expected.json` files are the output of the pinned Pandoc 3.14 with that extension on or off.

`handbook.epub` is an ordinary book: Folioforge's own EPUB of `../writer/handbook.json`, with a cover, pictures, notes and links between chapters. `cut-off.epub` is its first 3,000 bytes. Pandoc 3.14 made `handbook.expected.json`.
