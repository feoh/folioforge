# Options used together

`guide.json` was written for Folioforge as Markdown and turned into JSON with
the pinned Pandoc 3.14. The HTML and CSS files were written for Folioforge too.
Nothing here comes from Pandoc's tests.

`title-notes.json`, `numbered-links.json`, `heading-notes.json`, `many-links.json`, `metadata-links.json`, `figures.json`, `link-titles.json`, `bibliography-in-sections.json` and `slide-title-note.json` are documents written for Folioforge in Markdown and stored as the pinned Pandoc JSON. They cover how notes and links are numbered and placed, figures without HTML, Markua link titles and bibliographies in OPML.

`image-label-notes.json`, `at-signs.json`, `sentence-brackets.json`, `repeated-identifier.json`, `rules-before-slides.json`, `bibliography-between-sections.json` and `contents-of-parts.json` were made the same way. They cover differences found by converting one document with random combinations of options.

`line-ends-of-the-source.json`, `lists-in-definitions.json`, `notes-before-headings.json`, `fragile-captions.json` and `wrapped-block-attributes.json` were made the same way.

`computed-variables.json`, `control-characters.json` and `computed.template` were written for Folioforge. They cover variables that writers set and control characters in metadata.

`repeated-citeproc.json`, `table-caption-notes.json` and `space-before-dropped-markup.json` were made the same way.

`extension-effects.json` and `gate.png` were written for Folioforge. The document has one passage for each extension that changes the output of a word processor, e-book or slide writer.

`east-asian-runs.json`, `definition-quotations.json`, `code-line-breaks.json`, `invisible-inlines.json`, `invisible-in-headings.json`, `citation-locators.json`, `limits-in-displays.json`, `colons-after-brackets.json`, `notes-with-other-blocks.json` and `block-metadata.json` are documents written for Folioforge in Markdown and stored as the pinned Pandoc JSON. Each covers one difference that extension probes found.

`quotations-breaks-and-captions.json` was written for Folioforge as JSON. It covers what comparing plain text from real documents found: quotations at the start of list items, breaks and invisible spans in headings, exclamation marks before links, empty notes and definitions, and the attributes of a wrapped table caption.

`shortcut-links-off.json` was made from Markdown written for Folioforge and stored as the pinned Pandoc JSON. It covers reference links with `shortcut_reference_links` turned off.

`epub-identifiers.json` and `epub-identifiers-digits.json` were made from Markdown written for Folioforge, read without `auto_identifiers`, and stored as the pinned Pandoc JSON. They cover the identifiers that the EPUB writers make from titles under `gfm_auto_identifiers` and `ascii_identifiers`.

`empty-links.json` was written for Folioforge as JSON. It covers links without text, or with a text that only looks empty, to places within and outside the document.

`chunked-ascii.json` was made from Markdown written for Folioforge and stored as the pinned Pandoc JSON. It covers `--ascii` in every part of the pages of `chunkedhtml`.

`vimdoc-contents.json` was made from Markdown written for Folioforge and stored as the pinned Pandoc JSON. It covers titles with typographic punctuation and markup in the list of contents of `vimdoc`.

`table-heads-and-feet.json` was written for Folioforge as JSON. It covers tables with several rows in the head, a foot, line breaks in cells and cells that end in a space.

`element-citations.json` was made from Markdown written for Folioforge; its works are invented. It covers references as `element-citation` elements in JATS. `reference-list-without-references.json` was made the same way: without references, the list keeps its text.

`wide-tables.json` and `figure-legend.json` were written for Folioforge: tables with more
columns than fit the page, and a figure whose caption has several blocks.

`skipped-levels.json`, `harbour-citations.json`, `harbour.bib`, `harbour-short.csl`, `harbour-abbreviations.json`, `defaults-long-names.yaml` and `defaults-long-division.yaml` were written for Folioforge; the documents were written in Markdown and stored as the pinned Pandoc JSON, and the cited works are invented. They cover how option values are spelled on the command line and in defaults files, and `--natbib`, `--biblatex` and `--citation-abbreviations`.

`dusk.theme` and `editor-colors.theme` are highlighting themes written for Folioforge. The second takes its colors from `editor-colors` and the `Normal` style, and has names that are no tokens.

`before.openxml`, `after.openxml`, `openxml.template` and `data/templates/default.openxml` were written for Folioforge. `opendocument.template` and `data/templates/default.opendocument` are Pandoc's template (see `crates/folio-formats/templates/README.md`) with one more paragraph.

`surrounded.template`, `vimdoc-contents.template` and `numbered-contents.json` were written for Folioforge. The template has text right after the body, which shows how the body ends.

`media.json`, `media-present.json` and the files in `media` were written for Folioforge; `media/gate.png` and `media/gate#1.png` are copies of `gate.png`. The sound, film and PDF files hold only their first bytes. The first document also names files with a query, with a fragment and a file that is missing.

`media-images.json`, `media-unknown-type.json`, `svg-image.json` and `media/tide.svg` were written for Folioforge as well. The first is `media.json` without raw HTML.

`outer.xml`, `plainer.xml`, `defined-languages.json`, `inline-body.template` and `breakable.template` were written for Folioforge. The first definition uses rules of Python and C, which it does not contain.

`pdf-sections.json` was written for Folioforge.

`searched-pictures.json` was written for Folioforge; `pictures/lock.png` is a copy of `gate.png`. The document names the first picture without its directory.

`layout-math.json` was written for Folioforge; its formulas need two-dimensional layout.

`missing-picture.json`, `defaults-numbers.yaml` and `defaults-large-numbers.yaml` were written for Folioforge. They cover an image that does not exist and the text of numbers in defaults files.

`rewritten-gate.png` belongs to `extract-media-reset.md` alone. With an empty
`--extract-media=` Pandoc writes the image over itself, so a case that reads the
same file at that moment would find it empty.

`displayed-formulas.json` and `quoted-formulas.json` were made from Markdown written for Folioforge and stored as the pinned Pandoc JSON. They cover displayed formulas as pictures in Markdown, and quotation marks in formulas and references to equations for MathJax and KaTeX.

`defaults-unknown-style.yaml` was written for Folioforge. It names a highlighting style that does not exist.

`raised-and-lowered-digits.json` was made from Markdown written for Folioforge and stored as the pinned Pandoc JSON.

`defaults-self-contained.yaml` was written for Folioforge.

`office-data/` is a data directory. Its three files are the reference documents
of the DOCX, PPTX and ODT cases with one change each, in the main font, the text
of the title placeholder and a further paragraph style.

`wide-table.json` was written for Folioforge. Its columns have relative widths, and one cell is longer than a line.
