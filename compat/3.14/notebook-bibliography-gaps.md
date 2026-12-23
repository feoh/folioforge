# Notebook and bibliography gaps against Pandoc 3.14

Known differences in the `ipynb`, `bibtex`, `biblatex`, `csljson`, `ris`, `endnotexml`, `csv` and `tsv` adapters. `P` is the pinned Pandoc 3.14 binary and `F` is `folioforge`; both read standard input.

## Citation processing

`--citeproc` uses the hayagriva engine, not Pandoc's citeproc. Classification: engine difference. All commands below use `REFS`, a Markdown document with two entries `a` and `b` under `references`, followed by the text shown.

| Text | Command | Pandoc | Folioforge |
| --- | --- | --- | --- |
| `[@b, p. 3; see @a]` | `F -f markdown -t native --citeproc --csl crates/folio-formats/tests/fixtures/citeproc-author-date.csl` | formatted group | error: prefixes on multi-item groups are unsupported |
| `[@b, chap. 2 and passim]` | same | formatted locator | error: only page locators `p. N` |
| `N^[See @a.]` | same | formatted note | error: citations inside inline notes |
| `[-@a]` | same with `citeproc-numeric.csl` | formatted | error: needs an author-date style |
| `[@a]` | same | `Cite` around the formatted text | formatted text without the `Cite` |
| any | `F --citeproc` without `--csl` | Chicago author-date style | error: `--csl` is required (the default style has a separate license) |

## LaTeX in BibTeX fields

The fields are read by the parser in `crates/folio-formats/src/bib/latex.rs`. Classification: unsupported commands, kept as raw LaTeX. Replace `X` in `printf '@book{k, note = {X}}' | P -f bibtex -t native -s`.

| `X` | Pandoc | Folioforge |
| --- | --- | --- |
| `\num{1e5} \SI{3}{\meter} \unit{\kg}` | formatted numbers and units | raw commands |
| `\begin{quote}q\end{quote}`, other environments | contents without markup | raw `\begin` and `\end` around the contents |
| `\gls{y}`, `\acs{x}` | span with acronym attributes | raw command |
| `\hskip 1em y` | raw `\hskip 1em` | raw `\hskip`, text `1em` |
| `\today` | current date | raw command |

These close when the fields are read through the registered LaTeX reader. On the integration branch that reader matched 8 of 56 probe lines and this parser 34 of 56 before it was extended, so the switch waits for the rewritten reader.

## Files that Pandoc accepts

| Input | Pandoc | Folioforge |
| --- | --- | --- |
| EndNote XML whose end tag has another prefix bound to the same namespace, `<a:x xmlns:a="u" xmlns:b="u"></b:x>` | accepted | error: mismatched tag |
| Notebook media named with `..` or an absolute path | stored under that name | skipped with a warning, so that no output path can escape |
