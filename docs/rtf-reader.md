# RTF reader

Folioforge's RTF reader converts RTF into the document model; it never invokes Pandoc. Its rules come from observing pinned Pandoc 3.14, including the ones that lose content.

- **Paragraphs.** `\par`, `\pard`, `\cell` and list labels end a paragraph. Its first text decides what it is: a list paragraph (`\ls`), a heading (`\outlinelevel`, directly or through a style), a code block (all text in an `\fmodern` font and nothing else set), or a plain paragraph.
- **Styles.** Paragraph and character styles are replayed where they are used, following `\sbasedon`. A stylesheet entry without a number is what `\pard` applies.
- **Lists.** `\listtable` and `\listoverridetable` give the numbering style and start. A new item needs a `\listtext` or `\pntext` label; a paragraph without one continues the item before it.
- **Tables.** Rows, cells and nested tables (`\itap`, `\nestcell`) are read. As in Pandoc, there is no header row, alignment, width or cell merging, and table text that no `\cell` follows is dropped.
- **Text.** `\u` escapes with `\uc` fallbacks and surrogate pairs, and the `\ansi`, `\mac`, `\pc` and `\pca` character sets. Other code pages give a warning and are read as Windows-1252. Input that is not UTF-8 is read as Latin-1.
- **Other content.** `HYPERLINK` fields, bookmarks, footnotes (not `{\*\footnote`), document information, and PNG, JPEG and EMF pictures in hexadecimal or binary form with their goal sizes. Other picture kinds are dropped.

Groups nest up to 512 deep, lists and tables up to 200, and total work is bounded in proportion to the size of the source. A style that is based on itself is an error; Pandoc does not finish on one.

[The compatibility fixture notes](../crates/folio-formats/tests/compat/rtf/reader/README.md) list the tested surface.
