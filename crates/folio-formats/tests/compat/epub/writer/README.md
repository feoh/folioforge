# EPUB and chunked HTML writer fixtures

All inputs are Folioforge-authored:

- `handbook.md`: a small book with metadata, a cover, notes, code, a figure, a table, math, a Div around a section, and links within and between chapters.
- `structure.native`: nested Divs, headings with awkward identifiers and skipped levels, notes in headings, lists in notes and raw HTML with media.
- `metadata.md`: every metadata field that ends up in the package document.
- `elements.xml`: Dublin Core elements for `--epub-metadata`.
- `ordinary.json`, `two-chapters-cross-link.json`: minimal documents.
- `book.css`: the stylesheet the cases pass to both tools.
- `limpet.png`: the image of the matrix fixtures.

The JSON files next to the first three are their conversion by the pinned Pandoc 3.14 executable (SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`):

```sh
pandoc handbook.md -t json -o handbook.json
pandoc structure.native -t json -o structure.json
pandoc metadata.md -t json -o metadata.json
```

The cases in `compat/3.14/cases/{epub,epub2,epub3,chunkedhtml}.writer.json` compare whole packages. `compat/3.14/odf-epub-gaps.md` lists the known differences.

`bibliography-styles.json` was written for Folioforge. It checks that a page with
a bibliography gets the citation rules and its entry spacing.

`images-in-metadata.json` was written for Folioforge. It has images in shown and
unused metadata fields, which take part in the numbering of the media files. `swatch.jpg` is a copy of
`pdf/writer/raster-swatch.jpg`.
