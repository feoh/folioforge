# Typst output

Folioforge provides a native `typst` writer over its typed document model. It does not evaluate Typst, invoke Pandoc, run a shell, fetch network resources, or read document-referenced files. Output follows pinned Pandoc 3.14: tables with spans, widths and alignment, notes with several blocks, figures, citations, `typst:` attributes and math converted from TeX. Math that cannot be converted is shown as its TeX source. Like Pandoc, the writer names images and passes raw Typst through, so compiling its output can read files; the PDF route refuses documents with images or raw markup. `typst:` attribute values are restricted to literals and colors, because other values would run as code. Standalone output needs an explicit template.

The fixtures under `crates/folio-formats/tests/compat/typst/writer/` and `crates/folio-formats/tests/compat/line-layout/` are original documents; expected output is captured from the pinned reference.
