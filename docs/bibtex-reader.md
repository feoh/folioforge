# BibTeX and BibLaTeX readers

`folioforge -f bibtex -t json refs.bib` and `folioforge -f biblatex -t json refs.bib` read a bibliography into the document model the way Pandoc 3.14 does. The implementation is in `crates/folio-formats/src/bib/`, next to the existing BibTeX and BibLaTeX writers: `parse.rs` (source grammar), `latex.rs` and `compose.rs` (field LaTeX), `names.rs`, `sentence_case.rs`, `reference.rs` (field mapping) and `reader.rs` (cross-references and the `Reader` adapters). EDTF dates reuse the CSL JSON reader's date parser. There are no new dependencies. The readers never render citations and never invoke Pandoc, a shell or the network.

## Output shape

- The blocks are empty. Metadata has two keys: `nocite`, the `[@*]` wildcard `Cite`, and `references`, a `MetaList` of `MetaMap`s, one per entry in input order. `@xdata` entries are not output.
- Every reference has `id` (the entry key, case kept) and `type` (CSL type from the entry type, `""` when unknown) as `MetaString`. Other variables follow the reference's mapping: plain identifiers (`url`, `doi`, `isbn`, `issn`, `pmid`, `pmcid`, `call-number`, `other-ids`, `genre`, `language`) are `MetaString`; names are lists of maps with `family`, `given`, `dropping-particle`, `non-dropping-particle`, `suffix` or `literal` and an optional `comma-suffix: true`; dates are EDTF-style `MetaString`s; everything else is `MetaInlines`.

## Source grammar

- Text between entries is skipped, and `%` starts a comment to the end of the line, between entries and between the tokens of an entry. `@comment{…}`, `@preamble{…}` and `@string{name = value}` are recognized case-insensitively; anything else after `@` must be an entry delimited by braces.
- Field values are brace- or quote-delimited, macro names or numbers, joined with `#`. Macro and field names are case-insensitive, an undefined macro stands for its own lowercased name, an empty value (`title = ,`) is allowed, and a repeated field keeps its last value. `archiveprefix` and `primaryclass` are read as `eprinttype` and `eprintclass`.
- As in the reference's text-input preparation, a byte-order mark and carriage returns are removed and tabs are expanded to four-column stops. The input is ended with a newline and another newline is appended, so an error at the end of the input reports the line after the last one.

## Field interpretation

- Field values are LaTeX. The supported subset is listed at the top of `latex.rs`: brace groups (a non-empty group is an unattributed `Span`), accents composed to precomposed characters where Unicode has one, special letters and symbols, `--`/`---`, TeX quotes and apostrophes, `~`, math, font commands and declarations, `\url`, `\href`, `\\`, paragraphs, and unknown commands as `latex` `RawInline`s with their arguments. Soft breaks become spaces and paragraphs are concatenated. A field whose LaTeX does not parse (unclosed `$`, `\(` or brace group, a stray `}`, a `#1` parameter) is ignored, as in the reference.
- Titles (`title`, `subtitle`, `titleaddon`, `maintitle…`, `booktitle…`, `issuetitle…`, `shorttitle`, `series`, `eventtitle`, `origtitle`) are converted to sentence case unless `langid` or `hyphenation` names a non-English language. For `--citeproc` they keep their case too if the citations are in another language than English, by `lang` of the document or else by the style. Brace groups are protected; a protected group keeps the `nocase` class only if it contains a word starting with a lowercase letter and does not start inside a word. Journal titles keep their case.
- Names are split at ` and ` into `First von Last`, `von Last, First` and `von Last, Jr, First`. A whole name in braces and `others` are literals; run-together initials (`J.R.R.`) are spaced; BibLaTeX's `given=…, family=…, prefix=…, useprefix=true, suffix=…` form is read. `options = {useprefix=true}` makes particles non-dropping and `juniorcomma=true` sets `comma-suffix`. `editortype = {director}` moves `editor` to `director`.
- Dates come from EDTF `date`, `eventdate`, `origdate` and `urldate`, or else from `year`, `month` (number or three-letter name) and `day` with their `end…`, `event…`, `orig…` and `url…` forms. An unparseable year is kept as a literal date, and `year = {forthcoming}` also sets `status`.
- The two profiles differ only where the reference does: BibLaTeX splits `publisher`, `institution`, `school`, `organization`, `address`/`location` and `origlocation` at ` and ` and joins them with `;`, falls back from `address` to `location`, appends `addendum` to `note`, and renames inherited fields by entry type (below). BibTeX reads those fields whole and ignores `location` and `addendum`.

## Cross-references

`xdata` and then `crossref` copy every field the entry lacks from the named entries (several keys may be given). With BibTeX all fields are copied. With BibLaTeX the default biblatex inheritance applies: `ids`, `crossref`, `options`, `shorthand` and similar fields are never copied; a `book` or `mvbook` parent's `author` also becomes `bookauthor`; parent titles become `booktitle…` (book, collection, proceedings parents), `maintitle…` (multi-volume parents) or `journaltitle`/`journalsubtitle` (periodical parents), and `shorttitle` is not inherited.

## Errors

A syntax error is an error, never a panic: Folioforge exits 64, like the reference, and its message contains the reference's position and token, for example `(line 3, column 18):` and `unexpected 't'` (characters are written as Haskell's `show` writes them). It does not repeat the input file name, which the reader does not know. Non-UTF-8 input is rejected.

## Extensions

The reference lists only `east_asian_line_breaks` (off by default) for both formats. It is accepted, and it never changes the output, because these readers already turn every soft break into a space; the pinned `bibtex-reader-east-asian-on` and `biblatex-reader-east-asian-on` cases (readers `bibtex+east_asian_line_breaks` and `biblatex+east_asian_line_breaks`) and `crates/folio-formats/tests/bib_reader.rs` show this. Any other extension is rejected.

## Evidence

The fixtures, the reference outcomes and their provenance are in `crates/folio-formats/tests/compat/bib/reader/README.md`. The pinned cases are the `bibtex-reader-*` and `biblatex-reader-*` entries in `compat/3.14/cases/`: 15 per profile through `compat reader bibtex`/`biblatex`, plus one `east_asian_line_breaks` case each.

```sh
cargo run --locked --offline -p xtask -- compat reader bibtex \
  --pandoc /path/to/pandoc-3.14/bin/pandoc --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
cargo run --locked --offline -p xtask -- compat reader biblatex \
  --pandoc /path/to/pandoc-3.14/bin/pandoc --archive /path/to/pandoc-3.14-linux-amd64.tar.gz
```

Beyond the pinned fixtures, the behavior was surveyed with several thousand ad-hoc oracle probes: random titles, name lists and field combinations over every entry type, a LaTeX command survey, and mutation fuzzing of the fixtures (deleted, inserted and truncated characters) that compares exit status, error position and output.

## Limitations

- These LaTeX commands are not interpreted as the reference does: `\cite` and its variants (the reference makes a `Cite`), `\footnote` (a `Note`), `\textcolor` (a styled `Span`), `\bibstring` (a localized term), `\ttfamily`, `\today`, and macro definitions such as `\let`; they become raw LaTeX instead. Brace-less arguments to such commands, which make the reference drop the field, are also read as raw LaTeX. An unknown command followed by a number (`\foo 1.2`) does not take the number into its raw text.
- Only the BibLaTeX string keys seen in probes are resolved (`inpress`, `submitted`, `forthcoming`, `inpreparation`, `prepublished`, `jourser`, `newseries`, `oldseries`, `mathesis`, `phdthesis`, `candthesis`, `techreport`, `resreport`, `software`, `datacd`, `audiocd`, `patent`, `patentus`); other keys stay literal.
- An entry that is its own ancestor adds nothing to itself; the reference does not terminate on such input. Inherited text is limited to 256 MiB, and chains of entries with several parents each to 256 levels. More is an error.
- Groups, quotes and command arguments nested more than 256 levels deep are not parsed; the rest of the field is kept as text.
- The reference reads non-UTF-8 input as Latin-1 with a warning; Folioforge rejects it.
