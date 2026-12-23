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

## EPUB writer (not started)

`epub/writer.rs` is still the old stub: `package.opf`, no `toc.ncx`, title page,
stylesheet, media or metadata, and `epub2`/`epub3` are not registered. The two
documents in `epub-probes/` show the layout to produce:

```sh
pandoc epub-probes/book.md -t epub3 -o book.epub     # also -t epub2
```

- Members: `EPUB/{content.opf,toc.ncx,nav.xhtml}`, `EPUB/text/{title_page,cover,ch001…}.xhtml`,
  `EPUB/styles/stylesheet1.css`, `EPUB/media/file0.png…`, `META-INF/container.xml` and
  `META-INF/com.apple.ibooks.display-options.xml`.
- Text before the first level-one heading gets a chapter headed by the book title,
  with class `unnumbered`; without a title the heading is empty and its id is `section`.
- A chapter holds one top-level section. A Div holding a heading also starts one, and
  text after that Div gets a chapter of its own.
- `#id` links become `chNNN.xhtml#id`, even within a chapter; unknown ids stay as they are.
- Media are numbered by distinct source path; raw `<img>` and `<video>` are rewritten too.
  A missing file keeps its path with `../` in front.
- Notes are per chapter: `<a epub:type="noteref">` without `<sup>`, and `<aside
  epub:type="footnote">` in a closing section. Replacing notes with raw HTML before
  rendering avoids changing the HTML writer.
- The navigation goes three heading levels deep and drops notes and links.
- Vary per run and need named exceptions: `urn:uuid:` identifiers, `dcterms:modified`, and
  `dc:date` when the document has no valid date.

## EPUB reader

Unchanged except that link targets are no longer rewritten to heading ids. Still wrong
for the matrix fixture: `epub:type="noteref"` links and their `footnote` asides must
become notes. Entity references in `content.opf` text are dropped (`A &amp; B`), because
`parse_opf` ignores `Event::GeneralRef`. Section classes and soft breaks depend on the
HTML reader.
