# CSV and TSV tab-option probes

`tab-options.csv` and `tab-options.tsv` are small, locally authored fixtures with literal tabs inside quoted cell text (CSV) and as field delimiters (TSV). Their `*.expected.json` files are captured from the checksum-pinned Pandoc 3.14 binary. Pandoc produces the same table AST with the default tab width, `--tab-stop=2`, `--preserve-tabs`, and explicit-false/width-8 options; these options are accepted no-ops for these delimited readers. The cases in `compat/3.14/cases/csv.reader.json` and `tsv.reader.json` verify the CLI behavior.
