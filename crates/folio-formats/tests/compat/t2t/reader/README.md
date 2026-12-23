# txt2tags reader fixtures and reference probes

Every `.t2t` file here was written for Folioforge by the t2t-reader contributor; none is copied or adapted from the txt2tags distribution, its sample files, the Pandoc test suite, or another corpus. Fixture text, people, places and addresses are fictional; the files are CC0-1.0. `ordinary.t2t` is the independently authored ordinary real-world document: a short user guide for a fictional command-line tool, written in the style of a typical txt2tags project page (header, `%!` settings, comment, labelled sections, lists, a verbatim session, an options table, a quote, a definition list, a rule, bare URLs and an image).

Each `NAME.expected.json` is the exact stdout of the checksum-pinned Pandoc 3.14 Linux x86-64 reference (`compat/3.14/manifest.json`, archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`), captured from this directory with `TZ=UTC` and:

```sh
pandoc -f t2t -t json NAME.t2t > NAME.expected.json
pandoc -s -f t2t -t json NAME.t2t > NAME.standalone.expected.json
pandoc -f t2t+east_asian_line_breaks -t json east-asian.t2t > east-asian-breaks.expected.json
```

The reference reads the txt2tags header and `%!` settings only in standalone mode (`-s`, Pandoc's `readerStandalone`), so the header probes exist in both modes. The differential runner (`compat reader t2t`) re-runs the reference for the cases in `compat/3.14/cases/` (standalone cases pass `--standalone` to both programs); `tests/t2t_reader.rs` compares all snapshots offline, including the extension variant, which the runner cannot select.

| Fixture | Mode | Probe | Reference outcome |
| --- | --- | --- | --- |
| `empty.t2t` | plain | zero-byte input | empty document |
| `minimal.t2t` | plain | one line with a bold mark | one `Para` (a paragraph is a `Para` only when a newline follows that does not start a list) |
| `header.t2t` | `-s` | three-line header (title with marks, `;`-separated authors with blanks and marks, date), `%!` settings with blanks and mixed case, a repeated key, a labelled title, tagged area and tagged inline | `title`/`author` (`MetaList`)/`date` as inlines; settings as lower-cased `MetaString`s (the first `target` wins); tagged content becomes `RawBlock`/`RawInline` in the `target` format (`tex`) |
| `header.t2t` | plain | the same text without `-s` | the header lines are an ordinary paragraph, `%!` lines are comments, no metadata, tagged content is `html` |
| `headerless.t2t` | `-s` and plain | first line blank (no header) followed by a setting | `-s`: no title/author/date but `target` is read; plain: setting line is a comment |
| `title-only.t2t` | `-s` | title line, blank author and date lines | only `title` |
| `headings.t2t` | plain | `=`/`+` titles of levels 1–6, labels, indentation, unbalanced/badly labelled titles, marks in titles, an inner `=` | levels 1–5 with `[label]` identifiers (no automatic identifiers); level 6, unbalanced and bad labels stay paragraph text; marks in titles stay literal |
| `nested-lists.t2t` | plain | bullet, numbered and definition lists nested by indentation, blank lines inside items, an empty item, two blank lines, invalid markers, a tab-indented marker | nested lists as in source with Pandoc's list compaction; two blank lines do not end a list whose last item has continuation lines; invalid markers stay text; a leading tab makes a quote |
| `inline-marks.t2t` | plain | all seven marks, nesting, literal content in code/raw/tagged marks, extra fence characters, lone runs, spacing rules, unclosed marks, marks across a line break, `%` inside marks, macros | as in the reference, including literal extra fence characters, `Strong []` for a body that is a comment line, `%%infile` = input path, `%%outfile` = empty (stdout), unknown and upper-case macro names expanding to nothing |
| `tables.t2t` | plain | header row, cell padding alignment, short rows, `||` cell ends, comment rows, an empty cell, an empty row, an unterminated row, rows without blanks | `Table` with column alignments taken from the padding when uniform, short rows padded with empty cells, header rows trimmed to the body width |
| `blocks.t2t` | plain | verbatim, raw and tagged areas and lines, a comment area and line, three rule styles, a quote with a nested quote, an unclosed verbatim fence | `CodeBlock` (tabs kept), raw text as a `Para` with one `Str`, `RawBlock "html"`, comments dropped, `HorizontalRule`, nested `BlockQuote` |
| `tab-options.t2t` | plain | A tab in a fenced code block, with default, width-2, preserve, and explicit-false probes | Pandoc 3.14 accepts the options as no-ops; the code-block tab remains literal |
| `links.t2t` | plain | named links, images, a linked image, bare URLs with login/query/anchor, guessed `www`/`ftp` hosts, e-mail addresses with a query, non-links, a link label across lines, malformed queries | targets kept verbatim, link text percent-escaped, `mailto:` text for e-mail, rejected forms stay text |
| `truncated.t2t` | plain | source cut mid-element without a final newline: unclosed bold, code, table row, link and verbatim area | recovers: markers stay text, the open verbatim area runs to the end of input |
| `malformed-header.t2t` | `-s` | a header with only its title line, ending the input | reference exits 64 with `unexpected end of input` at line 3, column 1; Folioforge exits 64 with the same message and never panics |
| `east-asian.t2t` | plain and `+east_asian_line_breaks` | soft breaks between CJK, mixed and Latin lines | default keeps every `SoftBreak`; the extension drops those between two wide characters |
| `ordinary.t2t` | `-s` | the realistic user guide described above | complete AST match, including metadata |

Known gaps beyond these probes are listed in `docs/t2t-reader.md`.
