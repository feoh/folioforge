# Extension gaps

Observed with pinned Pandoc 3.14 (executable SHA-256
`c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). The names and defaults of
extensions come from one table, `crates/folio-formats/src/extensions.rs`, which a test compares
with `manifest.json`. These are open differences, not permitted normalizations.

## Refused

| Extension | Reproduction | Reason |
| --- | --- | --- |
| `sourcepos` in the readers `commonmark`, `commonmark_x`, `gfm` and `djot` | `printf '# a\n' \| folioforge -f commonmark+sourcepos -t native` | The readers do not keep source ranges, so it stays an error. The writers of these formats accept it, as it changes nothing there. |

## Accepted, but not honored in every combination

| Extension | Reproduction | Difference |
| --- | --- | --- |
| `shortcut_reference_links` in the Markdown and notebook writers | `printf '[a](b) c\n' \| pandoc -t markdown-shortcut_reference_links --reference-links` | Pandoc writes `[a][]`, Folioforge `[a]`. |
| `literate_haskell` in the LaTeX and Beamer writers | `extension-effects.json` with `-t latex+literate_haskell -s` | Pandoc loads `listings` in the preamble. |
| `literate_haskell` in the HTML and EPUB writers | the same document with `-t html+literate_haskell --syntax-highlighting=none` | Pandoc ends the code with a line end. |
| `gfm_auto_identifiers` in the EPUB writers | a title with an em dash and `-t epub+gfm_auto_identifiers --shift-heading-level-by=1` | The identifier made for the title page chapter differs. |

`extension-effects.json` is in `crates/folio-formats/tests/compat/options/`.

## Differences found by extension probes that also occur without extensions

Feed the input on standard input to both tools.

| Input and options | Pandoc | Folioforge |
| --- | --- | --- |
| `# Weir {.csl-bib-body .hanging-indent}`, `-t latex` or `-t docx` | formats the whole section as a bibliography | formats only a Div as one |
| `\begin{tabular}{>{\raggedright}ll}\multicolumn{2}{l}{wide} \\\end{tabular}`, `-f latex` | loses the text of the cell | keeps it (deliberate) |
| `\newcommand{\VERB}{\Verb[\}]}\begin{document} \VERB{}\end{document}`, `-f latex` | fails with a parse error | reads the document (deliberate) |
| a grid table whose rows are longer than its border, `-f markdown` | reads a table with misplaced text | reads a paragraph |
| `\foo[a]`, then a line `b`, `-f markdown` | raw inline in one paragraph | raw block and a paragraph |
| `a \newcommand{\x}{y} \x b`, `-f markdown` | one paragraph | splits the paragraph at the definition |
| a LaTeX environment indented in a list item, `-f org` | keeps one space of the indentation | removes it all |
| a simple table with a blank line in a row, `-f rst` | a table | paragraphs |
| `![Cap^[in cap]](p.png)`, `-t bbcode_fluxbb` | numbers the caption's note first | numbers the image's note first |
| `[#a b](#a%20b)`, `-t typst` | `label("a b")` | `label("a%20b")` |
| `<div markdown="1">a</div>`, `-f html -t mediawiki` | `markdown="1"` | `data-markdown="1"` |
| `[[cite:c]] cite:d`, `-f org -t man` and `-t vimdoc` | plain text; `cite:c` twice | a link request; `cite:c` once |
| ``` `` c`d `` ``` alone in a paragraph, `-t texinfo` | an `@example` | `@code` |
| `<aside epub:type="footnote" id="n"><p>b</p></aside>`, `-f html -t markua` | `A> b` | `b` |
| `Term` and raw HTML in a definition term, `-t plain` | keeps the space at the end | removes it |
| a control character in text, `-t plain` | writes it | writes its visible symbol |
| a note in the title with `lang: en-GB`, `-t docx` | sets the language of the note's text | does not |
| an `author` of one `MetaBlocks` paragraph, `-f json -t docx` or `-t pptx` | no author line | an author line |
| links without text to figures and headings, `-t docbook` | `<xref>` | `<link>` |
