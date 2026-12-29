# OpenDocument and EPUB: known gaps

Observed with pinned Pandoc 3.14.

## OpenDocument

- **Default look.** `styles.xml` without `--reference-doc` is Folioforge's own
  (`crates/folio-formats/reference/odt-styles.xml`). It differs from Pandoc's by
  policy, so `odt` and `fodt` pairs cannot match in the raw matrix. Conversion
  times differ too. Cases pass the same `--reference-doc` to both tools instead.
  `odt-writer-default-look` and `fodt-writer-default-look` run without one,
  compare everything but the look, and require every named style of Pandoc's.
- **Highlighted code.** Token boundaries come from the shared highlighter. Every
  other part of the output matches: compare with `--syntax-highlighting=none`.
- **StarMath annotations** keep a space where Pandoc joins two words that
  LibreOffice then reads as one name, as in `$\sin \frac12$`, `$G\frac{a}{b}$`
  or `$\infty x$`: deliberate, since the formula is lost when it is edited. The
  cases `*-writer-formula-joined-words` show it. Two more deliberate cases keep
  the braces of `$\{x\}_1$` (`*-writer-formula-lost-braces`) and of scripts in
  `\mathrm` (`*-writer-formula-upright-scripts`). All other spacing follows
  Pandoc, and the MathML of these formulas matches.
- A reference document's empty directory entries are not copied: deliberate,
  they hold nothing.
- **Members of unknown type** in a reference document are declared in the
  manifest as `application/octet-stream`; Pandoc copies but does not declare
  them. LibreOffice refuses Pandoc's file. Try any reference saved by
  LibreOffice that holds `ObjectReplacements/`.
- **Pictures in headers for `fodt`** are embedded once with one
  `draw:mime-type`. Pandoc repeats the attribute if the reference document has
  it, which is not well-formed.
- A reference document without `meta.xml` gives a package whose manifest does not
  declare it, as in Pandoc. LibreOffice refuses both files.
- A reference document without `styles.xml` is an error for `odt` as well as
  `fodt`: deliberate. Pandoc refuses it for `fodt` only, and writes an `odt`
  without the styles that its text refers to.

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
- **Remote media** are never fetched. As in Pandoc without a network, a missing
  file keeps its address with `../` in front.
- **`%h` in `--chunk-template`** can put quotation marks into addresses. Folioforge
  escapes them: deliberate, since Pandoc's quotation mark ends the attribute early.

## EPUB reader

- A table that is itself marked as a footnote becomes a note with all of its
  content: deliberate. Pandoc ends the note within the first cell and leaves the
  rest of the table in the text, with closing tags that nothing opens.
- The warning about a reference to a missing note comes once for each note and
  without the position in the chapter: deliberate, the position is in no file
  that the user has.
- A cut-off archive is refused with the same exit status but other words: Pandoc
  says `not enough bytes`, Folioforge that the end of the directory is missing.
  Deliberate: the message is more precise.
