# Default reference files

- `odt-styles.xml`: default `styles.xml` for `odt` and `fodt` output. Written for
  Folioforge and covered by its license. Its look differs from that of Pandoc's
  reference document; the style names, which the writers refer to, are the same.
- `odt-manifest.rdf`: the package description of a text document with content and
  styles. An unmodified copy of Pandoc's `odt/manifest.rdf`.
- `epub.css`: default stylesheet for the EPUB formats. An unmodified copy of
  Pandoc's `epub.css`.
- `odt-content.xml`, `odt-meta.xml` and `odt-package-manifest.xml`: with the two
  files above for `odt`, the document that `--print-default-data-file=reference.odt`
  prints. Written for Folioforge; the writer does not use them.

The two copies are from Pandoc 3.14, Copyright (C) 2006-2024 John MacFarlane,
under the GNU General Public License, version 2 or later. See "Data from Pandoc
under the GPL" in `LICENSES.md`.
