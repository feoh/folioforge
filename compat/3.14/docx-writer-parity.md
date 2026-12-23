# DOCX writer parity

Package comparisons give Pandoc and Folioforge the same Folioforge-authored `tests/compat/docx/writer/reference.docx`. The only normalization is `docx-core-created-modified-timestamps`. Without `--reference-doc` the two tools style their output with their own reference documents, so those packages differ in styles, theme and fonts by design.

Differences that remain, with a JSON document that shows each:

| Difference | Reproduction | Classification |
| --- | --- | --- |
| Pandoc writes a reference to a note inside a note but not the inner note itself; Folioforge writes both | `printf 'a^[b^[c]]' \| pandoc -t json` (as `Note` in `Note`) | deliberate: the reference file has a dangling reference |
| Pandoc repeats `w:jc` or `w:vertAlign` when alignment or scripts nest; Folioforge writes the inner one | a table inside an aligned table cell; `Subscript` inside `Superscript` | deliberate: the schema allows one |
| Task-list items (`☐`, `☒`) in tight lists use numbering definitions 992 and 993 in Pandoc | `printf -- '- [ ] a\n- [x] b\n'` | open |
| Links that occur only in metadata are not given a relationship | `biblatex`/`bibtex` matrix fixtures | open |
| Token styles follow Folioforge's shared highlighter | any highlighted code block | shared highlighter |
