# Notebook and bibliography gaps against Pandoc 3.14

Known differences in the `ipynb`, `bibtex`, `biblatex`, `csljson`, `ris`, `endnotexml`, `csv` and `tsv` adapters. `P` is the pinned Pandoc 3.14 binary and `F` is `folioforge`; both read standard input.

## Citation processing

`--citeproc` uses Folioforge's own CSL 1.0.2 processor in `crates/folio-formats/src/csl`. Each command starts with `printf`, whose output goes to `P` or `F` with `-f markdown -t plain -C`. `HEAD` stands for `---\nreferences: [{id: a, title: A},{id: b, title: B}]\n---\n`.

| Input and options | Pandoc | Folioforge | Classification |
| --- | --- | --- | --- |
| `---\nlang: de\nreferences: [{id: a, type: report, title: T, genre: G, number: 4, issued: 2001}]\n---\n[@a]` | `G Nr. 4.` | `G No. 4.` | data: the `hayagriva` 0.9.0 archive has older locale files than Pandoc for languages other than English, and gaps are filled from English. 0.10.1 needs `icu_collator`, which was not available offline |
| `HEAD[@a, *see [@b]*]` | `(B, n.d.)` and an entry for B | `(A, n.d., see [@b])` | citation inside markup inside the affix of another |
| `HEADx [@a, @b]` with a `class="note"` style and `-t native` | the inner `Cite` in the suffix holds the note of the outer one | the inner `Cite` holds its text without a note | order of nested citations; only the document tree shows it |
| `[@k]` with `--bibliography y.bib` and `@book{k, title={T}, year={1999/2000}}` | `T 1999/2000` | `T 1999–2000` | a year that is not a number is read as a date range |
| `---\nreferences: [{id: a, title: A, issued: 0999}]\n---\n[@a]` | `(A, n.d.)` | `(A 999 AD)` | the YAML reader keeps leading zeros of numbers |
| `x [a]{.csl-block} b` | a line break before `a` | none | `display="block"` in the Markdown and plain writers |
| `---\nreferences: [{id: r32, author: [{family: Lee, given: A. X.}, {family: Ab, given: B. Y.}, {family: Ab, given: A. Y.}, {family: Kim, given: A. Y.}], issued: 2000}, {id: r35, author: [{family: Lee, given: B. Y.}, {family: Ab, given: A. Y.}, {family: Kim, given: A. Y.}], issued: 2000}, {id: r39, author: [{family: Lee, given: B. Y.}, {family: Lee, given: B. Y.}, {family: Smith, given: B. X.}], issued: 2000}]\n---\n[@r39] [@r32] [@r35]` | `B. Y. Lee, B. Y. Lee, et al.` | `B. Y. Lee, Lee, et al.` | one reference names a person twice; Pandoc then gives the second mention its initials too |
| a dependent style, whose `independent-parent` is not the default style | fetches the parent | error that names the parent | no network access |

In a sample of 2,000 generated references and 4,000 citations, the default style, Harvard, Elsevier Harvard, Springer Basic, Copernicus, APSA, GB/T 7714 author-date and the full, shortened and Turabian note styles gave the same citations and entries as Pandoc; APA differed in 7 citations and MLA in 9.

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
