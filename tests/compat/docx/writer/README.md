# DOCX writer fixtures

`reference.docx` packs the reference parts that Folioforge ships in `crates/folio-formats/src/docx/reference/`; `build_reference.py` writes it and `build_reference.py --check` compares it with those parts. Every part was written for Folioforge. Pandoc and Folioforge both read this file in package comparisons, including the matrix.

The JSON documents were written for these cases, not taken from Pandoc: `ordinary-subset.json` (paragraphs, headings, simple lists), `internal-link.json` (a heading identifier and a link to it), `structure.json` (metadata, nested and restarted lists, table spans, notes, formulas, revisions, custom styles) and `figures.json` (single and side-by-side images and their sizes). `limpet.png` is the matrix image.

`task-lists.json` is an original document stored as Pandoc JSON; it covers task lists, links in metadata and highlighted code.

`section-divs.json` was written for Folioforge. Its Divs differ in whether they
hold exactly one section, which decides where their bookmark goes.

`property-values.json` was written for Folioforge. Its metadata mixes strings,
formatted text, truth values and lists, which reach the properties differently.

`build_variants.py` derives further reference documents from the same parts. `localized-styles.docx` identifies styles as Word does from German names and lacks some. `page-setup.docx` has two sections, headers, footers, media, lists and settings of its own. `body-pictures.docx` relates its text to two pictures in the package, a linked one and a header; `lost-picture.docx` to a picture that is not there. `reference-probe.json` is an original document that uses most styles and sizes images in every way.

`code-styles.json` holds code in several languages and runs once per built-in highlighting style, here and for PPTX. `divisions.json` has headings in and outside containers, with `toc`, `lof` and a German `lang` in its metadata.
