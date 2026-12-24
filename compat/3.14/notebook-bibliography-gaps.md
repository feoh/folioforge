# Notebook and bibliography gaps against Pandoc 3.14

Known differences in the `ipynb`, `bibtex`, `biblatex`, `csljson`, `ris`, `endnotexml`, `csv` and `tsv` adapters. `P` is the pinned Pandoc 3.14 binary and `F` is `folioforge`; both read standard input. Differences that have a case are not repeated here: they carry `known_gap` in `compat/3.14/cases`, and `xtask next` lists them.

## Citation processing

`--citeproc` uses Folioforge's own CSL 1.0.2 processor in `crates/folio-formats/src/csl`. Each command starts with `printf`, whose output goes to `P` or `F` with `-f markdown -t plain -C`. `HEAD` stands for `---\nreferences: [{id: a, title: A},{id: b, title: B}]\n---\n`.

| Input and options | Pandoc | Folioforge | Classification |
| --- | --- | --- | --- |
| a style whose `date-part` for the year has `suffix=")"` and that adds year suffixes | `(2002)a` | `(2002a)` | place of the year suffix |
| a dependent style, whose `independent-parent` is not the default style | fetches the parent | error that names the parent | no network access |

In a sample of 2,000 generated references and 4,000 citations, the default style, Harvard, Elsevier Harvard, Springer Basic, Copernicus, APSA, GB/T 7714 author-date and the full, shortened and Turabian note styles gave the same citations and entries as Pandoc; APA differed in 7 citations and MLA in 9.

In three sets of 800 generated documents, 730, 739 and 728 gave the same document tree as Pandoc.

## LaTeX in BibTeX fields

The fields are read by the parser in `crates/folio-formats/src/bib/latex.rs`. Classification: unsupported commands, kept as raw LaTeX. Replace `X` in `printf '@book{k, note = {X}}' | P -f bibtex -t native -s`.

| `X` | Pandoc | Folioforge |
| --- | --- | --- |
| `\today` | current date | raw command |

These close when the fields are read through the registered LaTeX reader. On the integration branch that reader matched 8 of 56 probe lines and this parser 34 of 56 before it was extended, so the switch waits for the rewritten reader.

## Files that Pandoc accepts

| Input | Pandoc | Folioforge |
| --- | --- | --- |
| Notebook media named with `..` or an absolute path | stored under that name | skipped with a warning, so that no output path can escape |
