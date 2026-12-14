# Pandoc JSON constructor fixture

`pandoc-1.23.1.2-all-constructors.json` is an authored synthetic document exercising every Block, Inline, and MetaValue constructor modeled by Folioforge, including citations, attributes, nested lists, figures, and a table. It was validated and normalized with the official Pandoc 3.14 Linux amd64 reference archive from `compat/3.14/manifest.json` (SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`). The fixture is not copied from Pandoc's source or test corpus.

The reference check is:

```sh
/path/to/pandoc-3.14/bin/pandoc --from=json --to=json pandoc-1.23.1.2-all-constructors.json -o /tmp/pandoc-normalized.json
```

The normalized JSON parses to the same value as the authored fixture (JSON object key order is irrelevant; array order is significant).

`pandoc-3.14-markdown-block-basics.json` is the direct JSON output of the pinned Pandoc 3.14 reader for the source embedded in `tests/markdown_reference.rs`. It covers YAML scalar metadata, attributed headings and fenced code, nested blockquotes/lists, and an aligned pipe table. It was generated using the archive above with `pandoc --from=markdown --to=json`; the fixture is compared semantically (without deleting or normalizing AST content).

`pandoc-3.14-markdown-block-structure.md` and `.json` are a source fixture and direct Pandoc 3.14 JSON result pinning the block-structure parity gaps closed against the reference: an unterminated `---` fence is a thematic break rather than metadata, adjacent ATX headings remain separate blocks, and a heading, fenced code block, list item, or blockquote on the line immediately after a heading or thematic break starts a fresh block instead of being absorbed into the preceding block. The source avoids a second `---` so the leading unterminated fence is never re-entered as YAML metadata.

`pandoc-3.14-markdown-div-caption.json` is another direct Pandoc 3.14 Markdown-reader output. It covers native HTML Div parsing, table caption parsing, and table attributes; the source is embedded in `tests/markdown_reference.rs`.

`pandoc-3.14-markdown-metadata-definition.json` is a direct Markdown-reader result for typed YAML scalar/list metadata plus a tight definition list. Its source is also embedded in `tests/markdown_reference.rs`.

`pandoc-3.14-markdown-simple-table.json` is direct output for a four-column Pandoc simple table with right/center/center/right alignment. It records the full table subtree and is checked without width or cell normalization.

`pandoc-3.14-markdown-grid-table.json` records a two-column grid table with Pandoc's default line-width-derived column fractions and every row/cell constructor.

`pandoc-3.14-markdown-multiline-table.json` captures a multi-line header, multiple blank-line-separated body rows, relative column widths, and a trailing `Table:` caption.

`pandoc-3.14-markdown-metadata-code-line-raw.json` covers the Pandoc title block, indented code, line blocks, native HTML Divs, and a raw TeX verbatim block. `pandoc-3.14-markdown-nested-multiline-table.json` covers a multi-line table nested inside a loose list item. Both are direct 3.14 reader results for sources embedded in `tests/markdown_reference.rs`.

`pandoc-3.14-markdown-extension-matrix.json` stores direct Pandoc 3.14 JSON results with each of ten block extensions explicitly enabled and disabled: `fenced_code_attributes`, `native_divs`, `line_blocks`, `table_captions`, `table_attributes`, `header_attributes`, `auto_identifiers`, `space_in_atx_header`, `four_space_rule`, and `startnum`. The test compares complete JSON documents and keeps semantic AST differences intact.

`pandoc-3.14-markdown-block-shapes.json` covers enabled/disabled cases for 21 additional block extensions, including interruption rules, lists, code/div blocks, definition lists, simple/pipe/grid/multiline tables, metadata, raw HTML/TeX, implicit figures, task lists, and native spans. The test compares each complete JSON document against Pandoc 3.14 without normalizing semantic content.

`pandoc-3.14-markdown-backtick-code-blocks.json` verifies that disabling `fenced_code_blocks` leaves the independent `backtick_code_blocks` extension in control; both extension states are direct Pandoc 3.14 JSON results.

`pandoc-3.14-markdown-inline.md` and `.json` are a source fixture and direct Pandoc 3.14 JSON result for nested emphasis/links, code-span delimiter runs, intraword underscores, escaping, smart punctuation, duplicate case-folded reference links, images, bracketed spans, math, citations, and inline notes. `pandoc-3.14-markdown-inline-extension-matrix.json` stores full enabled/disabled JSON results for 19 inline extensions: intraword underscores, strikeout, smart punctuation, dollar math, citations, footnotes, inline notes, inline-code attributes, bracketed spans, shortcut reference links, escaped line breaks, all-symbol escaping, hard and ignored line breaks, link attributes, mark, subscript, superscript, and double-backslash math. Both were generated with the checksum-pinned archive above and compared without semantic normalization.
