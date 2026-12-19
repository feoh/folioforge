# DokuWiki reader fixtures

All `.txt` inputs are independently authored for Folioforge (CC0-1.0); none is
copied or adapted from Pandoc's test corpus, the DokuWiki distribution or its
documentation. Every `*.expected.json` file is the unmodified `-t json` output
of the checksum-pinned Pandoc 3.14 executable for the matching input; files
named `NAME.VARIANT.expected.json` were produced with the extension override
recorded in `compat/3.14/cases/` (`dokuwiki-smart`,
`+auto_identifiers`, `+auto_identifiers+gfm_auto_identifiers`,
`+east_asian_line_breaks`, `+raw_html`).

| Input | Purpose |
| --- | --- |
| `empty.txt`, `minimal.txt` | empty and one-paragraph input |
| `namespace-links.txt` | absolute, relative, root, anchor, padded, interwiki and external link targets |
| `indented-lists.txt` | list nesting, mixed bullet/ordered kinds and indentation edge cases |
| `table-cells.txt` | header (`^`) versus body (`|`) cells, column alignment, empty and missing cells |
| `nowiki.txt` | `<nowiki>` and `%%` literal text |
| `link-adjacent-markup.txt` | literal and real markup touching links |
| `empty-list-item.txt` | empty list items and the bare-marker case |
| `nested-document.txt` | the probes above combined in one page |
| `unterminated-markup.txt` | truncated inline markup and an unclosed `<code>` (recovered as text) |
| `truncated-table.txt` | a table cut off mid-row; the reference aborts with a parse error (no expected JSON) |
| `garden-wiki.txt` | ordinary real-world page: a community-garden tool-shed handbook with headings, lists, a table, media, code/file blocks, a footnote, quotes, an e-mail address and a bare URL |
| `mediawiki-route-pair.txt` | independently authored DokuWiki-to-MediaWiki route probe: heading, strong text, external link and namespaced page link |
| `smart-punctuation.txt`, `heading-identifiers.txt`, `east-asian-breaks.txt`, `raw-blocks.txt` | extension on/off probes |

Expected outcomes, per-feature results and limitations are recorded in
`docs/dokuwiki-reader.md`.
