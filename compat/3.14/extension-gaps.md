# Extension gaps

Observed with pinned Pandoc 3.14 (executable SHA-256
`c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). The names and defaults of
extensions come from one table, `crates/folio-formats/src/extensions.rs`, which a test compares
with `manifest.json`. These are open differences, not permitted normalizations. A sweep probe
labeled `no_effect_observed` only matched on its named input; it does not close behavioral coverage.

## Differences found by extension probes that also occur without extensions

Feed the input on standard input to both tools. Differences that have a case are not repeated here: they carry `known_gap` in `compat/3.14/cases`, and `xtask next` lists them.

| Input and options | Pandoc | Folioforge |
| --- | --- | --- |
| `\begin{tabular}{>{\raggedright}ll}\multicolumn{2}{l}{wide} \\\end{tabular}`, `-f latex` | loses the text of the cell | keeps it (deliberate) |
| `\newcommand{\VERB}{\Verb[\}]}\begin{document} \VERB{}\end{document}`, `-f latex` | fails with a parse error | reads the document (deliberate) |
