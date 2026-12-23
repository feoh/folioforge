# RTF reader compatibility fixtures

`field-guide.rtf` is an independently authored synthetic field guide for this repository. It uses fictional authors/organizations and `example.org` URLs, and probes title/author metadata, nested style groups and reset, escaped braces, a non-BMP character represented as a UTF-16 surrogate pair, a CP1252 accent, a hyperlink field, a footnote, and a one-pixel PNG picture. `structures.rtf` separately probes a two-row/two-cell table and a bullet list. `east-asian.rtf` checks hard paragraph boundaries with the `east_asian_line_breaks` extension both off and on. `empty.rtf`, `minimal.rtf`, and `truncated.rtf` cover empty, minimal and malformed input.

Every `*.expected.json` is the exact Pandoc JSON result captured with the checksum-pinned Pandoc 3.14 Linux amd64 binary in `compat/3.14/manifest.json` (archive SHA-256 `c5f4720cdefb3f7bdc5d07202ef579feef0d1370773c873804dd8fdaa8c4f1b8`; binary SHA-256 `c6049d8f9f0bb8131d139193683bc91985a50e8fc57e05de865f010647a9d899`). The RTF reader route is run with:

```sh
cargo run --locked --offline -p xtask -- compat reader rtf \
  --pandoc /tmp/pandoc-3.14/bin/pandoc \
  --archive /tmp/pandoc-3.14-linux-amd64.tar.gz
```

| Probe | Pandoc 3.14 outcome |
| --- | --- |
| Empty / minimal RTF | Empty document / one paragraph, respectively |
| Nested formatting and groups | Exact ordered inline tree; group-local formatting resets |
| Escapes and Unicode | Braces, CP1252 `é`, and surrogate-pair emoji preserved |
| Hyperlink and footnote | `Link` and `Note` nodes in their source order |
| PNG picture | Picture target path and image AST match; the integration test separately checks bytes, SHA-256 digest, and media reference |
| Table and bullet list | Exact table cell order and bullet-list items |
| East Asian extension | On/off ASTs are identical for hard paragraph breaks |
| Truncated group | Pandoc reports `unexpected end of input`; Folioforge returns a bounded parse error and never panics |

The `tab-options.rtf` probe contains both an RTF `\\tab` control word and a literal source tab. Pandoc 3.14 produces the same AST at the default width, width 2, preserve mode, and explicit-false/width-8; the CLI accepts these options as no-ops for this reader.

Three further inputs were written for this repository and cover the reader in depth:

- `orchard-lists.rtf`: numbering styles and start numbers from the list tables, nested levels, item continuation, a note that contains a list, and an `\ls` number with no definition.
- `orchard-tables.rtf`: rows of unequal length, merge marks (which Pandoc ignores), several paragraphs, a note and a heading in cells, and a nested table.
- `signal-text.rtf`: styles, bookmarks, document information, character sets, Unicode fallbacks, every character format, code, fields, picture sizes and a paragraph that ends with the document. Its optional character style `Loud` applies to every paragraph because Pandoc files such styles as the default one.

See `docs/rtf-reader.md` for the rules that these establish.

`word-fields.rtf` was written for Folioforge. Its link fields have a blank before
the formatting of the instruction, as Word writes them.
