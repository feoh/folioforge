# Notebook and bibliography gaps against Pandoc 3.14

Known differences in the `ipynb`, `bibtex`, `biblatex`, `csljson`, `ris`, `endnotexml`, `csv` and `tsv` adapters. `P` is the pinned Pandoc 3.14 binary and `F` is `folioforge`; both read standard input.

## Citation processing

`--citeproc` uses Folioforge's own CSL 1.0.2 processor in `crates/folio-formats/src/csl`. Each command starts with `printf`, whose output goes to `P` or `F` with `-f markdown -t plain -C`. `HEAD` stands for `---\nreferences: [{id: a, title: A},{id: b, title: B}]\n---\n`.

| Input and options | Pandoc | Folioforge | Classification |
| --- | --- | --- | --- |
| `---\nlang: af\nreferences: [{id: a, type: book, title: T, author: [{family: D}], issued: 2001}]\n---\n[@a, p. 3-4]` | `(D 2001, pp. 3–4)` | `(D 2001, p. 3-4)` | English locator words in an Afrikaans document: Pandoc still reads `p.` and `pp.` as page labels there, Folioforge only the words of the locale (`bl.`, `bladsy`), which match. German, French and Slovenian documents match for the same inputs |
| `HEAD@a [see [@b]]` with `-t native` | `citationNoteNum = 1` for the outer citation | `2` | note number of a citation in the locator of an author-in-text one; only the document tree shows it |
| a style whose `date-part` for the year has `suffix=")"` and that adds year suffixes | `(2002)a` | `(2002a)` | place of the year suffix |
| `[@k]` with `--bibliography y.bib` and `@book{k, title={T}, year={1999/2000}}` | `T 1999/2000` | `T 1999–2000` | a year that is not a number is read as a date range |
| `---\nreferences: [{id: a, title: A, issued: 0999}]\n---\n[@a]` | `(A, n.d.)` | `(A 999 AD)` | the YAML reader keeps leading zeros of numbers |
| `x [a]{.csl-block} b` | a line break before `a` | none | `display="block"` in the Markdown and plain writers |
| a dependent style, whose `independent-parent` is not the default style | fetches the parent | error that names the parent | no network access |

In a sample of 2,000 generated references and 4,000 citations, the default style, Harvard, Elsevier Harvard, Springer Basic, Copernicus, APSA, GB/T 7714 author-date and the full, shortened and Turabian note styles gave the same citations and entries as Pandoc; APA differed in 7 citations and MLA in 9.

Differences in styles of our own. Write the style to `s.csl` inside `<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0">` and `</style>`, then run `printf -- '---\nreferences: [REFS]\n---\n%s\n' 'DOCUMENT' | P -f markdown -t plain -C --csl=s.csl`, and the same with `F`. Classification: Folioforge gaps in `crates/folio-formats/src/csl`, except where the row names another place.

| Style | REFS | DOCUMENT | Pandoc | Folioforge | Cause |
| --- | --- | --- | --- | --- | --- |
| `<citation><sort><key variable="issued"/></sort><layout><text variable="title"/></layout></citation>` | `{id: a, title: A, issued: 2001},{id: b, title: B, issued: {literal: ca. 1900}}` | `[@a; @b]` | `BA` | `AB` | a date given as text sorts before all others |
| `<citation><layout><text variable="title"/><date variable="issued"><date-part name="month"/></date></layout></citation>` | `{id: b, title: B, issued: {literal: ca. 1900}}` | `[@b]` | `B` | `Bca. 1900` | a date given as text only shows where the style asks for the year |
| `<citation disambiguate-add-names="true" et-al-min="2" et-al-use-first="1"><layout><names variable="author"/></layout></citation>` | `{id: a, author: [{family: Dunn, given: J.},{family: Dunn}]},{id: b, author: [{family: Dunn, given: J.},{family: Dunn, given: Bo}]}` | `[@a] [@b]` | `J. Dunn et al. J. Dunn et al.` | `J. Dunn, Dunn J. Dunn, Bo Dunn` | added names that differ only in the given name do not help |
| `<citation et-al-min="2"><layout><names variable="author"/></layout></citation>` | `{id: a, author: [{family: Dunn, given: J.},{family: Roe}]}` | `[@a]` | `J. Dunn, Roe` | `J. Dunn et al.` | `et-al-min` without `et-al-use-first` has no effect |
| `<citation><layout><names variable="author"><substitute><text variable="title"/></substitute></names><text variable="title" form="short" prefix=" "/></layout></citation>` | `{id: a, title: A, title-short: B}` | `[@a]` | `A B` | `A` | the short form of a substituted variable still shows |
| `<citation collapse="year"><layout><text term="no date"/></layout></citation>` | `{id: a},{id: b}` | `[@a; @b]` | `no dateno date` | `no date, no date` | delimiter between collapsed items without names or a date |
| `<citation><layout><text value="ab. cd" text-case="sentence"/></layout></citation>` | `{id: a}` | `[@a]` | `Ab. cd` | `Ab. Cd` | the last word of a text after a full stop; titles differ from this in Pandoc |
| `<citation><layout><text variable="title"/></layout></citation>` | `{id: a, title: A}` | `@a []` | `A` | `A []` | empty brackets after an author-in-text citation, in the Markdown reader |

In three sets of 800 generated documents, 730, 739 and 728 gave the same document tree as Pandoc.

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
