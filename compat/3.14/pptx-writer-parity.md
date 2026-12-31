# PPTX writer parity

Package comparisons give Pandoc and Folioforge the same `tests/compat/pptx/writer/reference.pptx`, which Folioforge's own script writes. The only normalization is `pptx-core-created-modified-timestamps`. Without `--reference-doc` the two tools use their own reference documents, so those packages differ in layouts, themes and fonts by design. `pptx-writer-default-look` compares everything else exactly, except where slides take the places of pictures from a layout, and requires the layouts that slides use to have Pandoc's names and files.

Differences that remain:

| Difference | Reproduction | Classification |
| --- | --- | --- |
| Formulas in speaker notes: Pandoc writes `a14:m` without declaring the prefix, which is not well-formed with namespaces; Folioforge wraps the shape as it does on slides | `printf '::: notes\n$x$\n:::\n' \| pandoc -o out.pptx` | deliberate: the reference part cannot be parsed |
| Characters that XML 1.0 forbids: Pandoc writes them, Folioforge drops them | a control character in text or a link | deliberate: the reference part cannot be parsed |
| `--toc` with a heading of only spaces: Pandoc stops with an internal error, Folioforge writes the slide | `Header 1 [Space]` as JSON with `--toc` | deliberate: reference failure |
| A reference document that lacks one of the seven layouts, or another part, gets Folioforge's own, not Pandoc's, in the same place | any such file | deliberate: Folioforge ships its own reference document |
| A layout without the placeholder that a slide needs: Pandoc stops, Folioforge uses the place in the slide master | a file saved by LibreOffice | deliberate: reference failure |
| Token boundaries follow Folioforge's shared highlighter; colors match in all built-in styles | any highlighted code block | shared highlighter |
