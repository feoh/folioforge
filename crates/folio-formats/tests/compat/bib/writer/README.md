# BibTeX and BibLaTeX writer fixtures

`field-notes.md` is an independently authored, fictional bibliography fixture licensed under the repository's MIT OR Apache-2.0 terms. It contains two records: a personal name with a non-dropping particle and suffix, a literal organization name, a UTF-8 accented title with protected braces/case, a journal record with an issued date range, and a conference record with a container title and a `crossref` field. A prose paragraph is included to verify that bibliography writers ignore document body blocks.

`field-notes.json` is the AST emitted from that source by the checksum-pinned Pandoc 3.14 executable recorded in `compat/3.14/manifest.json`. `field-notes.bib` and `field-notes.biblatex` are the pinned executable's direct `-f json -t bibtex` and `-f json -t biblatex` outputs. The minimal `empty.json` and zero-byte `.bib` / `.biblatex` outputs are separate probes captured from the same reference.

Observed behavior and limits:

- Entries and their IDs preserve metadata list order. The reference maps `article-journal` to `@article` and `paper-conference` to `@inproceedings`; supported fields are emitted in the target's expected order.
- Personal-name particles and suffixes are rendered into BibTeX name form; literal organizations are double-braced. UTF-8 accents remain literal Unicode. Later capitalized title words are case-protected, and literal braces are escaped inside that protection.
- BibTeX flattens an issued date range to `year = {1999--2001}` and `month = {feb--mar}`, losing day precision. BibLaTeX preserves the full range in `date = {1999-02-20/2001-03-04}`. CSL `crossref` is omitted by both pinned writers. The body is ignored, and `--standalone` does not change output.
- Only JSON → BibTeX/BibLaTeX writers are registered. BibTeX/BibLaTeX source parsing (`@string`, concatenation, and balanced-field syntax), full CSL schema normalization, many entry types/fields, and bibliography readers are not implemented. This does not claim full Pandoc compatibility.
