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
  (`crates/folio-formats/reference/epub.css`), and so is the page template of
  `chunkedhtml` without `--template`
  (`crates/folio-formats/templates/chunkedhtml.template`). Both differ from
  Pandoc's by policy. The matrix and the cases pass the same `--css` or
  `--template` to both tools.
- **Values that vary per run.** The exception `epub-generated-identity` masks
  random `urn:uuid:` identifiers, times of conversion and the generator name.
  With `SOURCE_DATE_EPOCH`, Folioforge also derives the identifier from the
  document; Pandoc's stays random.
- **Citation styles.** Pandoc adds eleven lines of CSS for bibliography entries to
  the head of each chapter that has some. They are Pandoc's own, so Folioforge
  leaves them out; its default stylesheet has rules for those entries.
- **`abstract-title`** is always "Abstract" unless the document sets it. Pandoc
  translates it into the document's language.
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
