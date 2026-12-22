# Man reader fixture provenance

All sources here were written for Folioforge and are dedicated to the public domain (CC0-1.0). None is copied or adapted from a third-party manual page, from Pandoc's test corpus, or from groff.

`tidewatch.1` is the ordinary real-world fixture: a complete manual page for a fictional tide-gauge logging tool, written the way a maintainer would write one by hand. It covers `.TH` metadata, `.SH`/`.SS`, a synopsis made of `.B`/`.RB`/`.RI`/`.br`, font escapes, `\-` options next to plain hyphens, `.TP` options with a bare `.IP` continuation, numeric and bullet `.IP` lists, an indented `.nf` block inside `.RS`, a `\&.` literal leading dot, a `.UR` link with trailing punctuation, and glyph escapes. Expected outcome: exit 0, the AST in `tidewatch.expected.json`.

Each `*.expected.json` is the exact `pandoc -f man -t json FILE` output of the checksum-pinned Pandoc 3.14 executable, run from this directory. `headings-no-auto-identifiers.expected.json` is the same reference run with `-f man-auto_identifiers`.

| Source | Probe | Expected outcome |
| --- | --- | --- |
| `empty.man` | empty input | exit 0, no metadata or blocks |
| `minimal.man` | `.TH` and one text line | exit 0, title/section metadata and one paragraph |
| `headings.man` | `.SH`/`.SS`, quoted and next-line headings, empty `.SH`, duplicate identifiers, a second `.TH` | exit 0 |
| `tagged-paragraph.man` | `.TP` with `.TQ`, `.IP` continuations, `.RS`/`.RE` in a definition, blank-line definitions, `.IP` bullet/ordered/tag lists | exit 0 |
| `minus-hyphen.man` | `\-` vs `-` vs `\(hy`, `\(mi`, `\(en`, `\(em`, `\[u2212]` | exit 0; `\-` and `-` are both U+002D, glyphs map to their code points |
| `font-escapes.man` | `\fB`/`\fI`/`\fR`/`\fP`, `\f(BI`, `\f[CB]`, `\f(CW`, spaces at font edges, alternating font macros | exit 0 |
| `literal-dot.man` | `\&.` and `\&'` at line start, comments, escaped backslashes, a heading starting with `.` | exit 0 |
| `code-blocks.man` | `.nf`/`.fi` and `.EX`/`.EE` | exit 0, font escapes dropped and blank lines kept |
| `tab-options.man` | `.nf` code with a literal tab; widths/preserve options are checked against Pandoc | all tested options are accepted no-ops; tabs remain literal |
| `links-synopsis.man` | `.UR`/`.UE`, `.MT`/`.ME`, `.SY`/`.OP`/`.YS` | exit 0 |
| `requests.man` | `.ds`, `.de` with `\\$1`, `.if`/`.ie`/`.el`, skipped layout requests | exit 0 |
| `tables.man` | tbl tables: a header row separated by `_`, `T{`/`T}` text blocks (equal relative widths), and a spanned column the reference replaces with a `TABLE` paragraph | exit 0 |
| `recovery.man` | stray `.RE`/`.fi`, unknown glyphs, `.UR` without `.UE`, unclosed `.RS` and `.nf` | exit 0 with the reference's recovery |
| `truncated-macro.man` | `.de` with no `..` terminator | reference exit 64, Folioforge exit 2, both report `line 7, column 1` / `unexpected end of input` |
| `bad-escape.man` | unterminated `\f[BI` | reference exit 64, Folioforge exit 2, both report `line 3, column 6` / `unexpected 'f'` |

The malformed cases share `empty.expected.json` as their nominal document because the runner compares only error behavior when the expected exit is nonzero.

Reading never opens `.so` include files, never runs programs, and evaluates no troff request beyond string/macro definitions and constant `n`/`t` conditions. The reader's scope and limitations are recorded in `docs/man-reader.md`.
