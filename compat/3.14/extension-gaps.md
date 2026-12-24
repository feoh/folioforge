# Extension gaps

Observed with pinned Pandoc 3.14 (executable SHA-256
`c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). The names and defaults of
extensions come from one table, `crates/folio-formats/src/extensions.rs`, which a test compares
with `manifest.json`. These are open differences, not permitted normalizations. A sweep probe
labeled `no_effect_observed` only matched on its named input; it does not close behavioral coverage.

## Refused

| Extension | Reproduction | Reason |
| --- | --- | --- |
| `sourcepos` in the readers `commonmark`, `commonmark_x`, `gfm` and `djot` | `printf '# a\n' \| folioforge -f commonmark+sourcepos -t native` | The readers do not keep source ranges, so it stays an error. The writers of these formats accept it, as it changes nothing there. The four reader override cases `ext-reader-*-sourcepos-override` pin the source range and refusal diagnostic and keep these readers and their `json` routes `candidate_gap`. |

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
| `### ` and a heading whose link tag is wider than the line, `-t vimdoc --toc -s` | keeps the indentation: `  ... \|tag\|` | ` \|tag\|` |
| `{"t":"Space"}` first in a heading, `-f json -t vimdoc` | no space before the heading | writes the space |
| a `SoftBreak` then a `LineBreak` in a heading, `-f json -t vimdoc --toc -s --wrap=none` | two spaces in the list of contents | one space |
| a highlighted code block (`{.haskell}`) that ends in several blank lines, `-t latex -s` | one more blank line at the end of the document | without it |
| a code block that ends in several blank lines, `-t vimdoc` | one blank line fewer after it | one more |
| `![x](missing.png)`, `-t ipynb` | exit status 99 (resource not found) | exit status 1 |
