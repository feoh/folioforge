# Notebook and bibliography gaps against Pandoc 3.14

Known differences in the `ipynb`, `bibtex`, `biblatex`, `csljson`, `ris`, `endnotexml`, `csv` and `tsv` adapters. `P` is the pinned Pandoc 3.14 binary and `F` is `folioforge`; both read standard input. Differences that have a case are not repeated here: they carry `known_gap` in `compat/3.14/cases`, and `xtask next` lists them.

## Citation processing

Owned by `tk-match-pandoc-s-citation-processing-citeproc-on-r-c90ca5`, not by the bibliography task.

`--citeproc` uses Folioforge's own CSL 1.0.2 processor in `crates/folio-formats/src/csl`. Each command starts with `printf`, whose output goes to `P` or `F` with `-f markdown -t plain -C`. `HEAD` stands for `---\nreferences: [{id: a, title: A},{id: b, title: B}]\n---\n`.

| Input and options | Pandoc | Folioforge | Classification |
| --- | --- | --- | --- |
| a localized date whose `date-part` for the year has `quotes="true"`, which CSL does not define | “2002”a | 2002a | attribute outside the schema |
| `collapse="year-suffix"` and a date with `text-case="uppercase"` | `2002A; b` | `2002A; B` | case of a collapsed suffix |
| a dependent style, whose `independent-parent` is not the default style | fetches the parent | error that names the parent | deliberate: no network access |
| `--csl` or `--bibliography` with an `http:` or `https:` address, also as metadata | fetches the file | error, nothing is fetched | deliberate: no network access |
| metadata of the document names a bibliography or a style outside the directories that the conversion may read, such as `bibliography: ../refs.bib` | reads the file | error, exit status 1; `--bibliography=../refs.bib` reads it | deliberate: a document may not open files of the user elsewhere |

The exit statuses for a file that is broken or not there are those of Pandoc: 4 for a style and for an unknown suffix, 25 for BibTeX, BibLaTeX and CSL JSON, 64 for RIS and YAML, 92 for BibTeX, BibLaTeX, RIS and styles that are not UTF-8, and 99 for a missing file, a directory and an empty name. The messages are Folioforge's own.

In a sample of 2,000 generated references and 4,000 citations, the default style, Harvard, Elsevier Harvard, Springer Basic, Copernicus, APSA, GB/T 7714 author-date and the full, shortened and Turabian note styles gave the same citations and entries as Pandoc; APA differed in 7 citations and MLA in 9.

In three sets of 800 generated documents, 730, 739 and 728 gave the same document tree as Pandoc.

## LaTeX in BibTeX fields

The fields are read by the parser in `crates/folio-formats/src/bib/latex.rs`. Commands it does not know are kept as raw LaTeX. No difference without a case is known.

## Files that Pandoc accepts

| Input | Pandoc | Folioforge |
| --- | --- | --- |
| Notebook media named with `..` or an absolute path | stored under that name | skipped with a warning, so that no output path can escape |
