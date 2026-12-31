# PPTX writer fixtures

`build_reference.py` writes `reference.pptx` and the parts of it that the writer embeds from `crates/folio-formats/src/pptx/reference`. The script, the wording and the theme colors are Folioforge's. The layout names are those that Pandoc looks for, and most positions, sizes and shape names are the same as in Pandoc's reference document; see "Default PowerPoint parts" in `LICENSES.md`. A unit test checks that the file and the embedded parts agree.

`slide-layouts.json` and `text-lists-and-notes.json` are documents written for Folioforge and stored as Pandoc JSON. `limpet.png` is a copy of the original drawing in `tests/compat/matrix`. Both tools get `reference.pptx` in these cases and in matrix comparisons.

`property-values.json` was written for Folioforge. Its metadata mixes strings,
formatted text, truth values and lists, which reach the properties differently.

`build_variant.py` derives `house-style.pptx` from `reference.pptx`: a second slide master, relationship numbers with gaps, media, a font, a table style and moved placeholders. `reference-probe.json` is an original deck that uses every layout.

`unlisted-sections.json` and `given-numbers.json` were written for Folioforge: headings that are not to be listed, and headings with a `number` attribute, here and in contents of other formats. `given-numbers.css` is a style sheet for a book.
