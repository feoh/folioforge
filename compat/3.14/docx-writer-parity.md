# DOCX writer parity

Package comparisons give Pandoc and Folioforge the same Folioforge-authored `tests/compat/docx/writer/reference.docx`. The only normalization is `docx-core-created-modified-timestamps`. Without `--reference-doc` the two tools style their output with their own reference documents, so those packages differ in styles, theme, fonts, web settings and application properties by design. `docx-writer-default-look` compares everything else exactly, and requires every style type, identifier and name that Pandoc defines.

Differences that remain, with a JSON document that shows each:

| Difference | Reproduction | Classification |
| --- | --- | --- |
| Pandoc writes a reference to a note inside a note but not the inner note itself; Folioforge writes both | `printf 'a^[b^[c]]' \| pandoc -t json` (as `Note` in `Note`) | deliberate: the reference file has a dangling reference |
| Pandoc repeats `w:jc` or `w:vertAlign` when alignment or scripts nest; Folioforge writes the inner one | a table inside an aligned table cell; `Subscript` inside `Superscript` | deliberate: the schema allows one |
| A displayed formula inside other formatting does not make the next paragraph a first paragraph | `Para [Strikeout [Math DisplayMath "x"]]`, then another `Para` | open |
| A list item that starts with a table of only empty cells: Pandoc puts the marker on the paragraph after the table | a `BulletList` item of `Table` and `Plain` | open |
| Token boundaries follow Folioforge's shared highlighter; colors match in all built-in styles | any highlighted code block | shared highlighter |
| `--top-level-division` with a heading inside a note: Pandoc puts a section break into the note | `a^[# b]` as `Header` in `Note` | deliberate: the schema allows no section there |
| Headings below level 1 get other section numbers | `Header 0` as JSON with `--number-sections` | open; no reader makes them |
| Titles of `--lof` and `--lot` are translated for 16 languages and are English in others | `lang: cs` with `--lof` | deliberate: Pandoc's translations are not ours to ship |
| Dutch titles use `ij` where Pandoc has the single character `ĳ`, and the Polish title of the list of tables follows LaTeX's `babel` | `lang: nl` or `lang: pl` with `--lof --lot` | deliberate |

With a reference document:

| Difference | Reproduction | Classification |
| --- | --- | --- |
| Parts that it lacks (styles, theme, fonts, web settings, `docProps/app.xml`) come from Folioforge's default | remove `word/theme/theme1.xml` | deliberate: Pandoc's file is not ours to ship |
| Settings that relate to a part which is not copied are left out, such as `w:attachedTemplate r:id` | any document made from a template | deliberate: the reference file has a dangling relationship |
| Relationship parts of parts that are not copied are left out | main document named `word/document2.xml` | deliberate: orphans |
| Page width that is not positive counts as unset; Pandoc writes pictures of negative size | `w:pgMar` wider than `w:pgSz` | deliberate |
| Media of unknown type are `application/octet-stream`; Pandoc knows some, such as `.xyz` | `word/media/a.xyz` | open |

## Reader

| Difference | Reproduction | Classification |
| --- | --- | --- |
| A comment that contains itself is read once; Pandoc does not finish | a `w:commentRangeStart` for a comment inside that comment | deliberate |
| Notes and comments that add up to more than the node limit are an error | 30 comments that each open the next ten times | deliberate |
| A caption whose paragraph mark was deleted joins the next caption; in Pandoc it joins the next text | `w:del` in the mark of a `Table Caption` before a table | open |
| A horizontal rule in a comment takes up a line | `v:rect o:hr` in a comment | open |
| `XE` fields are read as text instead of `indexref` spans | `<w:fldSimple w:instr="XE term">` | open |
| Order of empty spans when revisions of one kind nest | `w:ins` in `w:ins` with nothing else inside | open; Word does not write it |
