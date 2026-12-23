# OpenDocument and EPUB: known gaps

Observed with pinned Pandoc 3.14.

## OpenDocument

- **Default look.** `styles.xml` without `--reference-doc` is Folioforge's own
  (`crates/folio-formats/reference/odt-styles.xml`). It differs from Pandoc's by
  policy, so `odt` and `fodt` pairs cannot match in the raw matrix. Conversion
  times differ too. Cases pass the same `--reference-doc` to both tools instead.
- **Highlighted code.** Token boundaries come from the shared highlighter. Every
  other part of the output matches: compare with `--syntax-highlighting=none`.
- **`xrefs_name` and `xrefs_number`** are not implemented and are rejected.
- **StarMath annotations** in formula objects differ in spacing for lone or
  leading operators, for example `$(+)$` and `$\cup \cap$`.
- A reference document's empty directory entries are not copied.

## EPUB and chunked HTML writers

- **Default look.** The stylesheet without `--css` is Folioforge's own
  (`crates/folio-formats/reference/epub.css`). It differs from Pandoc's by
  policy, so the matrix and the cases pass the same `--css` to both tools. The
  page templates are Pandoc's.
- **Values that vary per run.** The exception `epub-generated-identity` masks
  random `urn:uuid:` identifiers, times of conversion and the generator name.
  With `SOURCE_DATE_EPOCH`, Folioforge also derives the identifier from the
  document; Pandoc's stays random.
- **`abstract-title`** follows the document's language from Folioforge's own list
  of translations, which can differ from Pandoc's in some languages.
- **Custom templates.** `--template` is rejected for the EPUB formats.
- **Remote media** are never fetched. As in Pandoc without a network, a missing
  file keeps its address with `../` in front.
- **Headings with a `role`** become section elements in Pandoc's HTML even without
  `--section-divs`, which also shows in `chunkedhtml`.
- **`%h` in `--chunk-template`** can put quotation marks into addresses. Folioforge
  escapes them; Pandoc does not.
- `chunkedhtml` writes the MathJax script element on one line.

## EPUB reader

- A table that is itself marked as a footnote loses its content; Pandoc keeps part
  of it.
- Pandoc warns about references to missing notes; Folioforge does not.
