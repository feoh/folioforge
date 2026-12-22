# Native reader fixtures

All `*.native` files here were written for Folioforge and are dedicated project test material under the repository's license. None are copied or adapted from Pandoc's test suite, the pandoc-types documentation, or another corpus.

Every `*.expected.json` file is the exact stdout of the official Pandoc 3.14 Linux amd64 executable from the archive pinned in `compat/3.14/manifest.json` (archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`, binary SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). Each was produced by running `pandoc -f native -t json <fixture>` from this directory. The one exception is `east-asian.plus-east_asian_line_breaks.expected.json`, which came from `-f native+east_asian_line_breaks`. Fixtures that Pandoc cannot read have no expected file. Their conformance cases point at `minimal.expected.json` only because the runner needs a document path, and that document is never compared.

## Cases

| Fixture | Probe | Conformance case | Result |
| --- | --- | --- | --- |
| `standalone-metadata.native` | Full `Pandoc (Meta {unMeta = fromList …}) […]` form in Pandoc's pretty-printed layout. Every `MetaValue` constructor, nested `MetaMap`, and a duplicate `title` key (the last one wins) | `native-reader-standalone-metadata` | full JSON match |
| `block-list.native` | Bare `[Block]` list (no metadata): header, paragraph, rule, code and raw blocks, line block with an empty line, `OrderedList` attributes, definition list, block quote | `native-reader-block-list` | full JSON match |
| `single-block.native` | One unbracketed `Div` with a full `Attr` (read as a one-block list) | `native-reader-single-block` | full JSON match |
| `inline-list.native` | `[Inline]` list (wrapped in one `Plain`) | `native-reader-inline-list` | full JSON match |
| `single-inline.native` | One `Link` (wrapped in `Plain`) | `native-reader-single-inline` | full JSON match |
| `minimal.native` | `[]`, the smallest readable document | `native-reader-minimal` | full JSON match |
| `string-escapes.native` | Unicode and control escapes: decimal, `\o`/`\O`, `\x`/`\X`, `\^A`, `\NUL`…`\DEL` names with `\SOH` vs `\SO\&H`, `\&` separators, string gaps (one across a line break), character-list `Text`, raw non-ASCII, a surrogate escape (becomes U+FFFD) and U+10FFFF | `native-reader-string-escapes` | full JSON match |
| `whitespace.native` | Tabs (expanded to a tab stop of 4, including inside strings), CRLF line ends, U+00A0, U+3000 and U+2003 between tokens, form feed, and a literal vertical tab inside a string | `native-reader-whitespace` | full JSON match |
| `tab-options.native` | Literal tab inside a code-block string, with default, width-2/8, preserve, and explicit-false probes | `native-reader-tab-options-*` | full JSON match |
| `latin1.native` | Invalid UTF-8 (Latin-1 `é` and `©`), decoded as Latin-1 | `native-reader-latin1` | full JSON match. Pandoc also warns `not UTF-8 encoded`, which Folioforge does not |
| `nested-table.native` | Nested table: a table inside a cell, row and column spans, intermediate head, `RowHeadColumns`, full `Attr` on table, head, body, row, cell, `Span` and `Code`, `Note` in a caption and in a nested cell, `Figure` | `native-reader-nested-table` | full JSON match |
| `precedence.native` | Constructor precedence: redundant parentheses, `Header (-1)`, `- 2`, hex/octal levels, an `Int` that wraps modulo 2^64, parenthesized tuple parts, no-space layout, `Citation` records in both layouts with extreme `Int`s, `Format` newtype, all decoration constructors, `ColWidth` as integer/fraction/exponent/hex/`NaN` | `native-reader-precedence` | full JSON match |
| `east-asian.native` | Soft breaks between wide, narrow, emphasized, quoted, Hangul, fullwidth and halfwidth text, in metadata and in a note | `native-reader-east-asian-default` | full JSON match |
| `trail-log.native` | Ordinary real-world document (see below) | `native-reader-independent` | full JSON match |
| `empty.native` | Zero-byte input | `native-reader-empty` | Pandoc exits 64 with `couldn't read native`. Folioforge exits 2 with `couldn't read native: line 1, column 1: expected a value, found end of input` |
| `truncated.native` | Truncated constructor: the final `Para`'s closing brackets are missing | `native-reader-truncated` | both fail with `couldn't read native` (Pandoc exit 64, Folioforge exit 2 at line 3, column 1) |
| `record-order.native` | `Citation` record with fields out of declaration order | `native-reader-record-order` | both fail with `couldn't read native` |
| `unparenthesized-argument.native` | Ambiguous `Emph Str "x"`, where a constructor argument is not parenthesized | `native-reader-unparenthesized-argument` | both fail with `couldn't read native` |
| `trailing-comment.native` | A complete value followed by a Haskell `--` comment (comments are not data) | `native-reader-trailing-comment` | both fail with `couldn't read native` |
| `unterminated-string.native` | String literal never closed | `native-reader-unterminated-string` | both fail with `couldn't read native` |

`tab-options.native` is a focused raw-tab code-block probe. Its pinned snapshots cover default width, widths 2/8, preservation, and explicit `--preserve-tabs=false`; the direct-reader test also verifies BOM/CRLF normalization and rejects a zero tab stop. The literal tab is source data, not the two-character `\\t` escape.

`trail-log.native` is an independently authored, ordinary volunteer trail-crew work report. Its layout is what `pandoc -t native -s` prints, which is how native files are usually produced and exchanged. Expected outcome:

- `MetaList` authors, and `MetaInlines` date, lang and title;
- headers with identifiers;
- a paragraph with a soft break, a link and a footnote;
- a bullet list with emphasis;
- a captioned two-column table with alignments and a header row;
- an ordered list with inline code;
- a block quote with a double-quoted span and an em dash escape (`\8212`);
- a captioned figure with an image.

## Extension on/off cases

`xtask compat reader native` passes only `--from=native`, so the extension variants run in `crates/folio-formats/tests/native_reader.rs` (`east_asian_line_breaks_on_off_match_pandoc_3_14`):

| Extension | Default | Off/on reference | Result |
| --- | --- | --- | --- |
| `east_asian_line_breaks` | off | `east-asian.expected.json` / `east-asian.plus-east_asian_line_breaks.expected.json` | match in the default, `-`, `+` and `+` then `-` states |

`extensions_pandoc_rejects_for_native_are_rejected` checks that other extension names (`smart`, `auto_identifiers`, `raw_html`) are rejected, as Pandoc rejects them.

## Metadata and media

Metadata is compared as part of the full JSON document in every case. Native input names images by path or URL and never embeds their bytes, so there is no media to hash. The Rust test asserts that `Document.media` and `media_references` stay empty.
