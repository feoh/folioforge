# BibTeX and BibLaTeX reader fixtures

Every `*.bib` file here was written by hand for Folioforge and is released as CC0-1.0. The people, organizations, records, DOIs and URLs are fictional (DOIs use the `10.5555` test prefix, URLs use `example.org`). Nothing is copied from Pandoc's test suite, biblatex's example files, or any published bibliography. `ordinary.bib` is an independently authored reading list for a coastal-erosion field course, written the way such a file is kept by hand: an `@string` journal macro, `%` comments, mixed brace and number values, accented author names, particles and a corporate author.

Each `NAME.bibtex.expected.json` and `NAME.biblatex.expected.json` is the exact `-f bibtex -t json` and `-f biblatex -t json` stdout of the checksum-pinned Pandoc 3.14 reference (`compat/3.14/manifest.json`, archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`) for `NAME.bib`. The `east-asian.*-east-asian-on.expected.json` files were produced with `-f bibtex+east_asian_line_breaks` and `-f biblatex+east_asian_line_breaks`.

Probe commands, run from this directory:

```sh
pandoc -f bibtex -t json NAME.bib > NAME.bibtex.expected.json
pandoc -f biblatex -t json NAME.bib > NAME.biblatex.expected.json
```

| Fixture | What it probes | Reference outcome |
| --- | --- | --- |
| `two-entries.bib` | Two entries: an `@inproceedings` with a particle name (`van der Meer`), a braced corporate author, an escaped accent (`Jos{\'e}`), a `crossref` to an `@proceedings`, and a multi-part `date` range; the parent has escaped accents (`Bj{\"o}rn {\O}stergaard`, `Troms{\o}`), `year` and a `month` macro | Exact match for both profiles. IDs stay in input order; the range is `2019-06-03/2019-06-07`. The child inherits editor, publisher and place. Only BibLaTeX turns the parent's `title` into the child's `booktitle`, so only the `biblatex` output has `container-title` (the BibTeX profile drops it) |
| `tab-options.bib` | A title containing a literal source tab | Same parsed title for default, `--tab-stop=2`, `--preserve-tabs`, and explicit-false/width-8 options in both reader profiles; CLI acceptance is pinned as a no-op |
| `empty.bib` | Empty file | `references: []` plus the `nocite` `[@*]` citation |
| `minimal.bib` | `@misc{lonely,}` | Only `id` and `type: ""` |
| `syntax.bib` | Text and `%` comments between entries, `@comment`, `@preamble`, case-insensitive `@STRING` with quoted and braced values, `#` concatenation, an undefined macro, numbers, a trailing `%` comment inside an entry, a repeated field, spaces around the key, and a multi-line value with an inner comment | Exact match. Undefined macros stand for their own lowercased names; the last repeated field wins |
| `names.bib` | `First von Last`, `von Last, First`, `von Last, Jr, First`, braced corporate names, `others`, run-together initials, a multi-word family name with particles, braced and accented name parts, the extended `given=…, family=…, prefix=…, useprefix=true` format, `bookauthor`/`translator`, `options = {useprefix=true}`, `editortype = {director}` and `juniorcomma` | Exact match |
| `dates.bib` | EDTF `date` values (full, range, open start and end, `~`, negative year, month 21, time of day), an unparseable `date` falling back to `year`, `year`/`month`/`day`, `endyear`/`endmonth`, literal years (`forthcoming`, `2001a`), full month names, `urldate`/`eventdate`/`origdate`, and `urlyear`/`urlmonth`/`origyear` | Exact match. `forthcoming` also sets `status` |
| `case.bib` | English sentence case: punctuation and sentence starts, braces (plain or `nocase` spans, and braces inside a word), all-caps, mixed case, hyphens, apostrophes, digits, emphasis, small caps, quotes, line breaks, the last word after a sentence end, non-English `langid`/`hyphenation`, `langidopts`, `subtitle`/`titleaddon`, `shorttitle`, `maintitle` and `booktitle` | Exact match |
| `latex.bib` | TeX accents (all sixteen commands, with literal and empty arguments), special letters and symbols (`\S`, `\copyright`, `\pounds`, …), dotless i, `--`/`---`, quotes, `~`, escaped specials, `\,`, control spaces, `\ldots`, font commands and declarations, `\enquote` and the `\mkbib…` commands, case-changing commands, math (including `\ensuremath` and an unclosed `$$`), `\url`, `\href`, `\nolinkurl`, unknown commands as raw LaTeX, paragraphs, `\\` and `\newline`, nested and empty groups, `C#`, and fields dropped for an unclosed `$` or a `#1` parameter | Exact match |
| `fields.bib` | The full field mapping for an `@article`, eprint URLs, `url=false`/`doi=false` options (ignored for `@online`), patents (`jurisdiction`), periodicals (`issuetitle`, dropped `note`, subtitles and addons next to a `maintitle`), thesis genres, magazine subtype, an `@unpublished` event, and `address` versus `location` | Exact match. The profiles differ: BibLaTeX splits publisher and place lists at `and` and joins them with `;`, prefers `location` when `address` is missing, and appends `addendum` to `note` |
| `types.bib` | Every BibTeX and BibLaTeX entry type, an unknown type and an uppercase type | Exact match. `@xdata` entries are not output; unknown types have `type: ""` |
| `crossref.bib` | `crossref` to `@proceedings`, `@mvbook` and `@periodical` parents, `xdata`, a crossref listing two parents, and a missing parent | Exact match. BibTeX copies every missing field; BibLaTeX renames titles (`booktitle`, `maintitle`, `journaltitle`), adds `bookauthor`, and skips `ids` and `shorttitle` |
| `east-asian.bib` | CJK text across line breaks, with `east_asian_line_breaks` off (default) and on | Identical: the reader already turns every soft break into a space |
| `ordinary.bib` | An ordinary seven-entry reading list (article, book, chapter, conference paper, thesis, report, dataset) | Exact match for both profiles |
| `malformed.bib` | A complete entry followed by one missing the comma after its key | Exit 64, `Error at "malformed.bib" (line 3, column 18):` / `unexpected 't'`; no partial output |
| `truncated.bib` | An entry cut off inside a braced value | Exit 64, `(line 5, column 1):` / `unexpected end of input` (the reference appends a newline before parsing) |

The error cases use `empty.*.expected.json` only as a placeholder `json_document`, because the runner needs a path. Folioforge exits 64 for them, and its message contains the reference's position and `unexpected …` text; it does not repeat the file name, which the reader does not know.

`commands.bib` is Folioforge-authored: each entry repeats one line of LaTeX in `note`, `title` and `journal`. It covers citation, footnote, quotation, color, language and font commands, declarations, verbatim text, raw commands with stars and spaced arguments, Unicode quotation marks and nested groups.

`several-parents.bib` and `long-chain.bib` were written for Folioforge: entries that name several parents, and a chain of 25 cross-references.
