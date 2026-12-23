# RTF writer fixtures

`field-notes.md` is an independently authored, fictional fixture licensed under the repository's MIT OR Apache-2.0 terms. It exercises escaped braces, nested bold/italic formatting, a non-BMP character, hyperlinks, a footnote, a one-pixel PNG data URI, a simple aligned table, a bullet list, standalone title metadata, and a raw HTML comment. `field-notes.json` is the AST emitted by the checksum-pinned Pandoc 3.14 binary in `compat/3.14/manifest.json`; the fragment and standalone `.rtf` files are the reference outputs from `-f json -t rtf`. `empty.json` and its fragment/standalone outputs are independent minimal probes, also captured with the pinned binary.

`sail-mending.json` is the pinned binary's AST of a second document written for this repository. Its fragment and its standalone form with a table of contents cover heading sizes, every list numbering style, default-style numbering by depth, item continuation, lists inside notes, definitions and tables, table cells with block content, quotation fallbacks, mathematics that cannot be flattened, and an image that cannot be found.

Observed behavior:

- Every list outside a note, table, definition or caption has its own number, and standalone output defines it in `\listtable`. Lists in those places are plain paragraphs with a typed marker.
- An item's marker replaces the first-line indentation of whatever its first block rendered to, so nested first items share one paragraph.
- Non-ASCII text becomes `\uN` over UTF-16 code units with a one-character fallback: `'`, `"` or `-` for quotation marks and dashes, ` ?` otherwise. Other control characters pass through unchanged, as in Pandoc.
- PNG and JPEG images are embedded as hexadecimal `\pict` data at the requested or natural size; a percentage counts as unspecified. Anything else becomes `[image: name]` with a warning. Remote images are not fetched.
- Tables have no spans: covered positions are empty cells. Only the first header row has a rule.
