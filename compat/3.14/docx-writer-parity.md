# DOCX writer parity

Package comparisons give Pandoc and Folioforge the same Folioforge-authored `tests/compat/docx/writer/reference.docx`. The only normalization is `docx-core-created-modified-timestamps`. Without `--reference-doc` the two tools style their output with their own reference documents, so those packages differ in styles, theme, fonts, web settings and application properties by design. `docx-writer-default-look` compares everything else exactly, and requires every style type, identifier and name that Pandoc defines.

Differences that remain, with a JSON document that shows each. Differences that have a case are not repeated here: they carry `known_gap` in `compat/3.14/cases`, and `xtask next` lists them.

| Difference | Reproduction | Classification |
| --- | --- | --- |
| Pandoc writes a reference to a note inside a note but not the inner note itself; Folioforge writes both | `printf 'a^[b^[c]]' \| pandoc -t json` (as `Note` in `Note`) | deliberate: the reference file has a dangling reference |
| Pandoc repeats `w:jc` or `w:vertAlign` when alignment or scripts nest; Folioforge writes the inner one | a table inside an aligned table cell; `Subscript` inside `Superscript` | deliberate: the schema allows one |
| Token boundaries follow Folioforge's shared highlighter; colors match in all built-in styles | any highlighted code block | shared highlighter |
| `--top-level-division` with a heading inside a note: Pandoc puts a section break into the note | `a^[# b]` as `Header` in `Note` | deliberate: the schema allows no section there |
| Titles of `--lof` and `--lot` are translated for 16 languages and are English in others | `lang: cs` with `--lof` | deliberate: Folioforge uses its own list of words, not Pandoc's translation files |
| Dutch titles use `ij` where Pandoc has the single character `ĳ`, and the Polish title of the list of tables follows LaTeX's `babel` | `lang: nl` or `lang: pl` with `--lof --lot` | deliberate |

With a reference document:

| Difference | Reproduction | Classification |
| --- | --- | --- |
| Parts that it lacks (styles, theme, fonts, web settings, `docProps/app.xml`) come from Folioforge's default | remove `word/theme/theme1.xml` | deliberate: Folioforge ships its own reference document |
| Settings that relate to a part which is not copied are left out, such as `w:attachedTemplate r:id` | any document made from a template | deliberate: the reference file has a dangling relationship |
| Relationship parts of parts that are not copied are left out | main document named `word/document2.xml` | deliberate: orphans |
| Page width that is not positive counts as unset; Pandoc writes pictures of negative size | `w:pgMar` wider than `w:pgSz` | deliberate |
| Media that are programs or documents, not pictures, sound, video, fonts or chemical data, are declared as `application/octet-stream`; Pandoc knows the types of some | `word/media/a.doc` | deliberate: Word shows no such file from `word/media` |

## Reader

| Difference | Reproduction | Classification |
| --- | --- | --- |
| A comment that contains itself is read once; Pandoc does not finish | a `w:commentRangeStart` for a comment inside that comment | deliberate |
| Notes and comments that add up to more than the node limit are an error | 30 comments that each open the next ten times | deliberate |
