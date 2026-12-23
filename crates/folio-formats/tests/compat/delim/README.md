# CSV and TSV reader fixtures

`reader/independent.csv` and `reader/independent.tsv` are Folioforge-authored CC0-1.0 probes with fictional inventory data. They exercise a quoted comma/tab in the header and a data field, blank cells, a trailing delimiter, and a multiline quoted field. The pinned Pandoc 3.14 outputs are stored as `*.expected.json` beside each input.

Pandoc 3.14's CSV reader honors RFC-style quotes, embedded delimiters, and embedded newlines. Its TSV reader is deliberately different: quotes are literal characters, tabs split fields even inside quoted text, and physical newlines split records. The TSV expected fixture captures this observed behavior rather than imposing CSV quoting semantics.

The compatibility inputs also cover empty and header-only files, CSV preservation of whitespace-only cells, Pandoc TSV's leading-whitespace trimming (including a whitespace-only cell becoming empty), an unterminated CSV quote (reference parse error), and an unterminated TSV quote (literal text). The older `independent.csv` at this directory root tests variable row width: Pandoc uses the first record as the header, pads short records, and ignores excess fields. All fixtures and outputs in this directory are test data only; normal conversions never invoke Pandoc.

`reader/cells.csv` and `reader/cells.tsv` are Folioforge-authored: blanks around cells, quoted cells with doubled quotes and line ends, quotation marks inside plain cells, blank records, and records shorter and longer than the head.
