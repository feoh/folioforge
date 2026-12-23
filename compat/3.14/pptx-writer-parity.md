# PPTX writer parity

Package comparisons give Pandoc and Folioforge the same Folioforge-authored `tests/compat/pptx/writer/reference.pptx`. The only normalization is `pptx-core-created-modified-timestamps`. Without `--reference-doc` the two tools use their own reference documents, so those packages differ in layouts, themes and fonts by design.

Differences that remain:

| Difference | Reproduction | Classification |
| --- | --- | --- |
| Formulas in speaker notes: Pandoc writes `a14:m` without declaring the prefix, which is not well-formed with namespaces; Folioforge wraps the shape as it does on slides | `printf '::: notes\n$x$\n:::\n' \| pandoc -o out.pptx` | deliberate: the reference part cannot be parsed |
| Characters that XML 1.0 forbids: Pandoc writes them, Folioforge drops them | a control character in text or a link | deliberate: the reference part cannot be parsed |
| `--toc` with a heading of only spaces: Pandoc stops with an internal error, Folioforge writes the slide | `Header 1 [Space]` as JSON with `--toc` | deliberate: reference failure |
| A reference document that lacks one of the seven layouts gets Folioforge's own layout, not Pandoc's | any such file | deliberate: Pandoc's file is not ours to ship |
| Token styles follow Folioforge's shared highlighter and the default style | any highlighted code block | shared highlighter |
